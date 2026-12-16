import * as fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { saveSessionExport, type SessionExportRequest } from "./session-export";

vi.mock("node:fs/promises", async (original) => {
  const actual = await original<typeof fs>();
  return { ...actual, writeFile: vi.fn(actual.writeFile) };
});
const actualFs = await vi.importActual<typeof fs>("node:fs/promises");
const owner: SessionExportRequest = { projectRoot: path.resolve("export-owner"), sessionId: "session-1", format: "json", assistantId: "aio" };

function exported(format: "markdown" | "json" = "json") {
  const filename = `session-1.${format === "json" ? "json" : "md"}`;
  return { type: "session.exported" as const, filename,
    content: `${format} full history: first-page\n最后一页 😀\n${filename}.aio-events.jsonl`,
    companions: [{ filename: `${filename}.aio-events.jsonl`, content: '{"sequence":1,"text":"原始事件"}\n' }],
    message_count: 501, revision: 77 };
}

describe("native complete-session export", () => {
  beforeEach(() => { vi.mocked(fs.writeFile).mockImplementation(actualFs.writeFile); });

  it.each(["markdown", "json"] as const)("writes the full %s transcript and every AiO companion without replacing existing files", async (format) => {
    const destination = await fs.mkdtemp(path.join(os.tmpdir(), "session-export-"));
    const snapshot = exported(format);
    await fs.writeFile(path.join(destination, snapshot.filename), "keep existing");
    const load = vi.fn(async () => snapshot);
    const result = await saveSessionExport({ ...owner, format }, async () => destination, load);
    expect(load).toHaveBeenCalledExactlyOnceWith({ ...owner, format });
    expect(result).toEqual({ directory: expect.any(String), files: [snapshot.filename, snapshot.companions[0].filename], messageCount: 501, revision: 77 });
    expect(path.dirname(result!.directory)).toBe(destination);
    expect(await fs.readFile(path.join(result!.directory, snapshot.filename), "utf8")).toBe(snapshot.content);
    expect(await fs.readFile(path.join(result!.directory, snapshot.companions[0].filename), "utf8")).toBe(snapshot.companions[0].content);
    expect(await fs.readFile(path.join(destination, snapshot.filename), "utf8")).toBe("keep existing");
    const second = await saveSessionExport({ ...owner, format }, async () => destination, load);
    expect(second!.directory).not.toBe(result!.directory);
  });

  it("cancels before requesting content or creating a bundle", async () => {
    const load = vi.fn();
    expect(await saveSessionExport(owner, async () => null, load)).toBeNull();
    expect(load).not.toHaveBeenCalled();
  });

  it("freezes explicit ownership before the native dialog awaits navigation", async () => {
    const destination = await fs.mkdtemp(path.join(os.tmpdir(), "session-export-owner-"));
    const request = { ...owner };
    const load = vi.fn(async () => exported());
    await saveSessionExport(request, async () => { request.sessionId = "different-session"; request.projectRoot = path.resolve("different-root"); delete request.assistantId; return destination; }, load);
    expect(load).toHaveBeenCalledExactlyOnceWith(owner);
  });

  it.each([
    { ...owner, format: "html" }, { ...owner, sessionId: "" }, { ...owner, assistantId: "other" },
  ])("rejects an invalid native export request before prompting", async (request) => {
    const choose = vi.fn(); const load = vi.fn();
    await expect(saveSessionExport(request as SessionExportRequest, choose, load)).rejects.toThrow();
    expect(choose).not.toHaveBeenCalled(); expect(load).not.toHaveBeenCalled();
  });

  it.each(["../escape.json", "C:\\escape.json", "stream:payload", ".", "..", "name.", "name ", "NUL.json"])("rejects unsafe exported filename %s before writing", async (filename) => {
    const destination = await fs.mkdtemp(path.join(os.tmpdir(), "session-export-invalid-"));
    await expect(saveSessionExport(owner, async () => destination, async () => ({ ...exported(), filename }))).rejects.toThrow(/filename/i);
    expect(await fs.readdir(destination)).toEqual([]);
  });

  it("rejects case-insensitive duplicate companion names and malformed content", async () => {
    const destination = await fs.mkdtemp(path.join(os.tmpdir(), "session-export-invalid-"));
    const snapshot = exported();
    await expect(saveSessionExport(owner, async () => destination, async () => ({ ...snapshot, companions: [{ filename: snapshot.filename.toUpperCase(), content: "overwrite" }] }))).rejects.toThrow(/duplicate/i);
    await expect(saveSessionExport(owner, async () => destination, async () => ({ ...snapshot, content: null }))).rejects.toThrow(/content/i);
    expect(await fs.readdir(destination)).toEqual([]);
  });

  it("propagates core errors without creating a bundle", async () => {
    const destination = await fs.mkdtemp(path.join(os.tmpdir(), "session-export-error-"));
    await expect(saveSessionExport(owner, async () => destination, async () => { throw new Error("Session was deleted"); })).rejects.toThrow("Session was deleted");
    expect(await fs.readdir(destination)).toEqual([]);
  });

  it("reports a failed write and removes only its new incomplete bundle", async () => {
    const destination = await fs.mkdtemp(path.join(os.tmpdir(), "session-export-write-error-"));
    await fs.writeFile(path.join(destination, "keep.txt"), "user content");
    vi.mocked(fs.writeFile).mockImplementation(async (...args: Parameters<typeof fs.writeFile>) => {
      if (String(args[0]).endsWith(".jsonl")) throw new Error("disk full");
      return actualFs.writeFile(...args);
    });
    await expect(saveSessionExport(owner, async () => destination, async () => exported())).rejects.toThrow("disk full");
    expect(await fs.readdir(destination)).toEqual(["keep.txt"]);
    expect(await fs.readFile(path.join(destination, "keep.txt"), "utf8")).toBe("user content");
  });
});
