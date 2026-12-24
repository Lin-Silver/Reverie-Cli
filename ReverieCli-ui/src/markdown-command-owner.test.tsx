// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import { replyCommandOwner, submitMarkdownCommand, type MarkdownCommandOwner, type MarkdownCommandRequest, type MarkdownCommandResult } from "./markdown-command";

const ordinary: MarkdownCommandOwner = { projectRoot: "G:/项目 根目录", sessionId: "reply" };
const aio: MarkdownCommandOwner = { ...ordinary, assistantId: "aio" };
const workbench = vi.fn();
const navigation: unknown[] = [];
const navigate = (event: Event) => navigation.push((event as CustomEvent).detail);
function result(request: MarkdownCommandRequest, terminalOwner: MarkdownCommandOwner): MarkdownCommandResult {
  return { ...request, status: "submitted", reused: true, terminal: { ...terminalOwner, id: "chosen",
    requestId: request.requestId, language: request.language,
    cwd: request.projectRoot, shell: "sh", pid: 123, state: "running", createdAt: "test", logPath: "test.log" } };
}
beforeEach(() => {
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  window.addEventListener("reverie:workbench", navigate);
});
afterEach(() => { cleanup(); vi.resetAllMocks(); navigation.length = 0; window.removeEventListener("reverie:workbench", navigate); });

it.each([["ordinary", ordinary], ["AiO", aio]] as const)("accepts the exact nested %s terminal owner", async (_name, owner) => {
  workbench.mockImplementation(async (_operation: string, request: MarkdownCommandRequest) => result(request, owner));
  render(<AnswerMarkdown commandOwner={owner}>{"```sh\necho selected\n```"}</AnswerMarkdown>);
  expect(workbench).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
  await screen.findByText("已提交到用户终端");
  expect(workbench).toHaveBeenCalledTimes(1);
  expect(navigation).toHaveLength(2);
  expect(navigation[1]).toMatchObject({ terminalSelection: { owner, terminal: { id: "chosen", ...owner,
    requestId: workbench.mock.calls[0][1].requestId, language: "sh" } } });
});

it.each([
  ["ordinary result carrying an AiO terminal", ordinary, aio],
  ["AiO result carrying an ordinary terminal", aio, ordinary],
  ["same session in a foreign project", aio, { ...aio, projectRoot: "G:/other" }],
  ["same project in a foreign session", aio, { ...aio, sessionId: "other" }],
] as const)("rejects %s and never selects or resubmits it", async (_name, owner, terminalOwner) => {
  workbench.mockImplementation(async (_operation: string, request: MarkdownCommandRequest) => result(request, terminalOwner));
  const view = render(<AnswerMarkdown commandOwner={owner}>{"```sh\necho selected\n```"}</AnswerMarkdown>);
  fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
  expect((await screen.findByRole("alert")).textContent).toContain("命令提交结果与回复归属不一致");
  expect(screen.queryByText("已提交到用户终端")).toBeNull();
  expect(navigation).toHaveLength(1);
  view.rerender(<AnswerMarkdown commandOwner={owner}>{"```sh\necho selected\n```\nmore"}</AnswerMarkdown>);
  fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
  expect(workbench).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("button", { name: "复制代码" })).toBeTruthy();
});

for (const [kind, owner] of [["ordinary", ordinary], ["AiO", aio]] as const) {
  it.each(["manual terminal", "missing requestId", "missing language", "different requestId", "different language"])(
    kind + " rejects a command acknowledgement with %s", async variant => {
      const copy = vi.fn().mockResolvedValue(undefined);
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: copy } });
      workbench.mockImplementation(async (_operation: string, request: MarkdownCommandRequest) => {
        const reply = result(request, owner);
        const { requestId, language, ...manual } = reply.terminal;
        const terminal = variant === "manual terminal" ? manual
          : variant === "missing requestId" ? { ...manual, language }
          : variant === "missing language" ? { ...manual, requestId }
          : variant === "different requestId" ? { ...reply.terminal, requestId: "earlier" }
          : { ...reply.terminal, language: "python" };
        return { ...reply, terminal };
      });
      const markdown = "```sh\necho once\n```";
      const view = render(<AnswerMarkdown commandOwner={owner}>{markdown}</AnswerMarkdown>);
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "运行命令" })); });
      expect(navigation).toEqual([{ tab: "session", sessionTab: "terminal", commandOwner: owner }]);
      expect(screen.queryByText("已提交到用户终端")).toBeNull();
      expect(screen.getByRole("alert").textContent).toContain("命令提交结果与回复归属不一致");
      view.rerender(<AnswerMarkdown commandOwner={owner}>{markdown + "\nmore"}</AnswerMarkdown>);
      const run = screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement;
      expect(run.disabled).toBe(true);
      fireEvent.click(run);
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "复制代码" })); });
      expect(copy).toHaveBeenCalledExactlyOnceWith("echo once\n");
      expect(workbench).toHaveBeenCalledExactlyOnceWith("terminal-run-block", { ...owner, code: "echo once\n", language: "sh", requestId: expect.any(String) });
    },
  );
}

it("keeps the viewed path for the same Windows project reported with a native drive prefix", async () => {
  const viewed = { projectRoot: "G:/work space", sessionId: "reply" };
  const native = { projectRoot: String.raw`\\?\G:\work space`, sessionId: viewed.sessionId };
  const controls = { ...viewed, onStop: () => undefined };
  const owner = replyCommandOwner({ id: viewed.sessionId, metadata: { workspace_path: native.projectRoot } }, controls);
  expect(() => structuredClone(owner)).not.toThrow();
  expect(owner).toEqual(viewed);
  expect(replyCommandOwner({ id: viewed.sessionId, metadata: { workspace_path: native.projectRoot + "-other" } }, viewed)).toBeUndefined();
  workbench.mockImplementation(async (_operation: string, request: MarkdownCommandRequest) => result(request, native));
  await expect(submitMarkdownCommand({...viewed, requestId:"fixture", language:"sh", code:"echo fixture"})).resolves.toMatchObject({terminal:native});
});


it.each([undefined, null, "aio"])("keeps supported assistant ownership %j", assistantId => {
  const viewed = assistantId === "aio" ? aio : ordinary;
  expect(replyCommandOwner({ id: viewed.sessionId, metadata: { workspace_path: viewed.projectRoot, assistant_id: assistantId } }, viewed)).toEqual(viewed);
});

for (const viewed of [ordinary, aio]) {
  it.each(["other", "", false, 0, [], {}])("keeps unknown assistant ownership %j unavailable for " + (viewed.assistantId || "ordinary"), async assistantId => {
    const commandOwner = replyCommandOwner({ id: viewed.sessionId, metadata: { workspace_path: viewed.projectRoot, assistant_id: assistantId } }, viewed);
    expect(commandOwner).toBeUndefined();
    const copy = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: copy } });
    render(<AnswerMarkdown commands commandOwner={commandOwner}>{"\x60\x60\x60sh\necho owned\n\x60\x60\x60"}</AnswerMarkdown>);
    const run = screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement;
    expect(run.disabled).toBe(true);
    expect(screen.getByText("此回复的项目或会话不可用")).toBeTruthy();
    fireEvent.click(run);
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "复制代码" })); });
    expect(copy).toHaveBeenCalledExactlyOnceWith("echo owned\n");
    expect(workbench).not.toHaveBeenCalled();
    expect(navigation).toEqual([]);
  });
}
