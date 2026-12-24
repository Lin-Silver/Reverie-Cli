// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FileBrowser } from "./FileBrowser";
import { I18nProvider } from "./i18n";

let serial = 0;
let frames: (() => void)[] = [];
beforeEach(() => {
  frames = [];
  vi.stubGlobal("requestAnimationFrame", (fn: () => void) => { frames.push(fn); return frames.length; });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });
const pathA = "source/one.txt";
const pathB = "source/two.txt";
const fileA = { relativePath: pathA, text: "disk\nshort\nthird\nfourth", version: "a", size: 20, newline: "lf", bom: false };
const fileB = { ...fileA, relativePath: pathB, text: "B\nBB\nBBB", version: "b" };
const draft = "much longer first line\nlonger second line\nunsaved third";
const requested = (path: string, line: number, sequence: number) => ({path, line, sequence});
function fixture(override?: (operation: string, payload: Record<string, unknown>) => unknown) {
  const root = "C:/file-line-fixture-" + (++serial);
  const workbench = vi.fn(async (operation: string, payload: Record<string, unknown>) => {
    const result = override?.(operation, payload);
    if (result !== undefined) return result;
    if (operation === "list-directory") return { directory: ".", entries: [], truncated: false };
    const file = payload.file === pathB ? fileB : fileA;
    if (operation === "preview") return { ...file, path: file.relativePath, kind: "text", modifiedAt: "synthetic", totalLines: file.text.split("\n").length, offset: 0, next: null };
    if (operation === "read-file") return file;
    throw new Error("Unexpected operation " + operation);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  return { workbench, contents: (selection: ReturnType<typeof requested>, language: "en-US" | "zh-CN" = "en-US") =>
    <I18nProvider language={language}><FileBrowser root={root} running={false} requested={selection} onDraft={vi.fn()}/></I18nProvider> };
}
async function editor() { return await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "File content editor" }); }
async function flush() { await act(async () => { frames.splice(0).forEach(fn => fn()); }); }
function caretAtThirdLine(text: string) { return text.split("\n").slice(0,2).join("\n").length+1; }

it("jumps to the requested line inside the unsaved draft without re-reading or discarding it", async () => {
  const { contents, workbench } = fixture();
  const view = render(contents(requested(pathA,1,1)));
  const input = await editor();
  await flush();
  fireEvent.change(input, { target: { value: draft } });
  input.setSelectionRange(0,0);
  view.rerender(contents(requested(pathA,3,2)));
  expect(input.value).toBe(draft);
  expect(input.selectionStart).toBe(caretAtThirdLine(draft));
  expect(input.selectionEnd).toBe(input.selectionStart);
  expect(document.activeElement).toBe(input);
  expect(workbench.mock.calls.filter(([op]) => op === "preview")).toHaveLength(1);
  expect(workbench.mock.calls.filter(([op]) => op === "read-file")).toHaveLength(1);
  expect(workbench.mock.calls.some(([op]) => op === "save-file")).toBe(false);
});

it("uses the actual displayed cached draft instead of the shorter disk version after reopening", async () => {
  const { contents, workbench } = fixture();
  const view = render(contents(requested(pathA,1,1)));
  const first = await editor();
  await flush();
  fireEvent.change(first, { target: { value: draft } });
  view.unmount();
  render(contents(requested(pathA,3,2)));
  const second = await editor();
  expect(second.value).toBe(draft);
  await flush();
  expect(second.selectionStart).toBe(caretAtThirdLine(draft));
  expect(workbench.mock.calls.filter(([op]) => op === "read-file")).toHaveLength(2);
  expect(workbench.mock.calls.some(([op]) => op === "save-file")).toBe(false);
});

it("does not let an earlier frame apply its old file line to the newly opened document", async () => {
  const { contents } = fixture();
  const view = render(contents(requested(pathA,4,1)));
  await editor();
  expect(frames).toHaveLength(1);
  view.rerender(contents(requested(pathB,2,2)));
  const input = await editor();
  await waitFor(() => expect(input.value).toBe(fileB.text));
  expect(frames).toHaveLength(2);
  const [old,newest] = frames.splice(0);
  await act(async () => newest());
  expect(input.selectionStart).toBe(2);
  await act(async () => old());
  expect(input.selectionStart).toBe(2);
});

const page = (offset: number, relativePath = pathA) => ({
  relativePath, path: relativePath, kind: "text", modifiedAt: "synthetic", version: "big", size: 100,
  totalLines: 6, offset, text: offset === 4 ? "line five\nline six" : "line one\nline two", next: offset === 4 ? null : 2,
});
it("opens a distant read-only source line at its exact page and keeps explicit page navigation independent", async () => {
  const { contents, workbench } = fixture((op,p) => op === "preview" ? page(Number(p.offset)) : op === "read-file" ? Promise.reject(new Error("File exceeds editing limit")) : undefined);
  const view = render(contents(requested(pathA,5,1)));
  await screen.findByText("line five");
  expect(view.container.querySelector(".source-line.selected code")?.textContent).toBe("line five");
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(workbench.mock.calls.filter(([op]) => op === "preview").map(([,p]) => [p.file,p.offset])).toEqual([[pathA,0],[pathA,4]]);
  fireEvent.click(screen.getByRole("button", { name: "Previous page" }));
  await screen.findByText("line one");
  expect(workbench.mock.calls.filter(([op]) => op === "preview").map(([,p]) => p.offset)).toEqual([0,4,0]);
  expect(view.container.querySelector(".source-line.selected")).toBeNull();
  expect(workbench.mock.calls.some(([op]) => op === "save-file")).toBe(false);
});

const expectedLocationError = (language: "en-US" | "zh-CN") => language === "zh-CN"
  ? "文件已变更，或无法确认请求的源代码行。请重新加载文件后重试。"
  : "The file changed or the requested source line could not be confirmed. Reload the file and try again.";

it.each(["en-US", "zh-CN"] as const)("rejects a mismatched page receipt and gives the retry guidance in %s", async language => {
  const { contents, workbench } = fixture((op,p) => op === "preview" ? page(Number(p.offset), Number(p.offset) === 4 ? pathB : pathA) : op === "read-file" ? Promise.reject(new Error("File exceeds editing limit")) : undefined);
  render(contents(requested(pathA,5,1), language));
  expect((await screen.findByRole("alert")).textContent).toBe(expectedLocationError(language));
  expect(screen.queryByText("line five")).toBeNull();
  expect(workbench.mock.calls.filter(([op]) => op === "preview").map(([,p]) => [p.file,p.offset])).toEqual([[pathA,0],[pathA,4]]);
});


it("does not issue a distant page read after the original file owner was superseded", async () => {
  let denyRead: (reason: Error) => void = () => {};
  const { contents, workbench } = fixture((op,p) => {
    if (p.file !== pathA) return undefined;
    if (op === "preview") return page(Number(p.offset));
    if (op === "read-file") return new Promise((_resolve,reject) => { denyRead = reject; });
  });
  const view = render(contents(requested(pathA,5,1)));
  await waitFor(() => expect(workbench).toHaveBeenCalledWith("read-file", expect.objectContaining({file:pathA})));
  view.rerender(contents(requested(pathB,2,2)));
  const other = await editor();
  expect(other.value).toBe(fileB.text);
  await act(async () => denyRead(new Error("File exceeds editing limit")));
  expect(workbench.mock.calls.filter(([op]) => op === "preview").map(([,p]) => [p.file,p.offset])).toEqual([[pathA,0],[pathB,0]]);
  expect(other.value).toBe(fileB.text);
});

it("does not replace the current document with a late distant page acknowledgement", async () => {
  let finishPage: (value: ReturnType<typeof page>) => void = () => {};
  const { contents, workbench } = fixture((op,p) => {
    if (p.file !== pathA) return undefined;
    if (op === "preview") return Number(p.offset) === 4
      ? new Promise(resolve => { finishPage = resolve; }) : page(0);
    if (op === "read-file") return Promise.reject(new Error("File exceeds editing limit"));
  });
  const view = render(contents(requested(pathA,5,1)));
  await waitFor(() => expect(workbench).toHaveBeenCalledWith("preview", expect.objectContaining({ file:pathA, offset:4 })));
  view.rerender(contents(requested(pathB,2,2)));
  const other = await editor();
  expect(other.value).toBe(fileB.text);
  await act(async () => finishPage(page(4)));
  expect(other.value).toBe(fileB.text);
  expect(screen.queryByText("line five")).toBeNull();
});

it.each(["en-US", "zh-CN"] as const)("reports changed revision and explicit retry in %s", async language => {
  const { contents, workbench } = fixture((op,p) => {
    if(op === "preview") return { ...page(Number(p.offset)), version: Number(p.offset) === 4 ? "changed" : "big" };
    if(op === "read-file") return Promise.reject(new Error("File exceeds editing limit"));
  });
  render(contents(requested(pathA,5,1), language));
  expect((await screen.findByRole("alert")).textContent).toBe(expectedLocationError(language));
  expect(screen.queryByText("line five")).toBeNull();
  expect(workbench.mock.calls.filter(([op]) => op === "preview").map(([,p]) => p.offset)).toEqual([0,4]);
});


it.each(["project", "session", "assistant"] as const)("does not issue a stale file read after the %s owner changes", async (kind) => {
  let finish: (value: ReturnType<typeof page>) => void = () => {};
  const workbench = vi.fn(async (operation: string, payload: Record<string, unknown>) => {
    if (operation === "list-directory") return { directory: ".", entries: [], truncated: false };
    if (operation === "preview") return new Promise(resolve => { finish = resolve; });
    throw new Error("Unexpected stale read for " + String(payload.file));
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  const root = "C:/file-owner-fixture-" + (++serial);
  const contents = (changed: boolean) => <I18nProvider language="en-US">
    <FileBrowser root={changed && kind === "project" ? root + "-other" : root}
      sessionId={changed && kind === "session" ? "other" : "old"}
      assistantId={changed && kind === "assistant" ? "aio" : undefined}
      running={false} requested={changed ? null : requested(pathA,5,1)} onDraft={vi.fn()} />
  </I18nProvider>;
  const view = render(contents(false));
  await waitFor(() => expect(workbench).toHaveBeenCalledWith("preview", expect.objectContaining({ projectRoot: root, sessionId: "old", file: pathA, offset: 0 })));
  view.rerender(contents(true));
  await act(async () => finish(page(0)));
  expect(workbench.mock.calls.filter(([op]) => op === "preview")).toHaveLength(1);
  expect(workbench.mock.calls.some(([op]) => op === "read-file" || op === "save-file")).toBe(false);
  expect(screen.queryByText("line one")).toBeNull();
});


it("uses the current language for a pending page response without issuing another file request", async () => {
  let finish: (value: ReturnType<typeof page>) => void = () => {};
  const { contents, workbench } = fixture((op,p) => {
    if (op === "preview") return Number(p.offset) === 4 ? new Promise(resolve => { finish = resolve; }) : page(0);
    if (op === "read-file") return Promise.reject(new Error("File exceeds editing limit"));
  });
  const selection = requested(pathA,5,1);
  const view = render(contents(selection, "en-US"));
  await waitFor(() => expect(workbench).toHaveBeenCalledWith("preview", expect.objectContaining({ file:pathA, offset:4 })));
  view.rerender(contents(selection, "zh-CN"));
  await act(async () => finish({...page(4), version: "changed"}));
  expect((await screen.findByRole("alert")).textContent).toBe(expectedLocationError("zh-CN"));
  expect(workbench.mock.calls.filter(([op]) => op === "preview").map(([,p]) => p.offset)).toEqual([0,4]);
  expect(workbench.mock.calls.filter(([op]) => op === "read-file")).toHaveLength(1);
});
