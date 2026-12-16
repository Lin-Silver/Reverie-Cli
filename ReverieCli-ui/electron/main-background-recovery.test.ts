import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { describe, expect, it, vi } from "vitest";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const start = source.indexOf("async function recoverBackgroundRuns(){");
const end = source.indexOf("\nipcMain.handle(\"core:request\"", start);
if (start < 0 || end < 0) throw new Error("Background run recovery could not be located.");
const body = stripTypeScriptTypes(source.slice(start, end));
const recoveryFactory = new Function("deps", `const { bridge, knownWorkspaceRoots, log, executeCoreRequest, assertCoreAction } = deps; ${body}\nreturn recoverBackgroundRuns;`);

function recoveryHarness(runs: Record<string, unknown>[]) {
  const bridge = { request: vi.fn(async () => ({ runs })) };
  const executeCoreRequest = vi.fn(async () => ({}));
  const log = vi.fn();
  const recover = recoveryFactory({
    bridge,
    knownWorkspaceRoots: ["C:/project"],
    log,
    executeCoreRequest,
    assertCoreAction: (action: string) => action,
  }) as () => Promise<void>;
  return { bridge, executeCoreRequest, log, recover };
}

describe("queued background run recovery", () => {
  it("restores an attachment-only request with an explicitly empty prompt", async () => {
    const attachment = { id: "attachment-1", relativePath: ".reverie/attachments/input.txt", name: "input.txt" };
    const run = { id: "run-attachment-only", session_id: "session-1", state: "queued", revision: 3, configuration_revision: 1,
      configuration: { version: 1, settings: {} }, execution_root: "C:/project", request: { prompt: "", attachments: [attachment] } };
    const { executeCoreRequest, recover } = recoveryHarness([run]);

    await recover();

    expect(executeCoreRequest).toHaveBeenCalledWith("runPrompt", expect.objectContaining({
      prompt: "",
      attachments: [attachment],
      projectRoot: "C:/project",
      sessionId: "session-1",
      restoredRunId: "run-attachment-only",
    }), run.request, run);
  });

  it.each([
    { id: "missing-prompt", request: { attachments: [{ id: "attachment-1" }] } },
    { id: "invalid-prompt-type", request: { prompt: 7, attachments: [{ id: "attachment-1" }] } },
    { id: "empty-request", request: { prompt: "", attachments: [] } },
  ])("skips queued runs without a prompt or attachments: $id", async run => {
    const { executeCoreRequest, log, recover } = recoveryHarness([{ ...run, session_id: "session-1" }]);

    await recover();

    expect(executeCoreRequest).not.toHaveBeenCalled();
    expect(log).toHaveBeenCalledWith(expect.stringContaining(run.id));
  });
});
