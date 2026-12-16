// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import type { MarkdownCommandOwner, MarkdownCommandRequest, MarkdownCommandResult } from "./markdown-command";

const workbench = vi.fn();
const copy = vi.fn();
const navigation: unknown[] = [];
const navigate = (event: Event) => navigation.push((event as CustomEvent).detail);
const body = "echo '中文 \\ once'\n";
const markup = "```sh\n" + body + "```";
const clipboardMessage = "无法复制代码，请选择正文后复制。";
const submissionMessage = "命令提交未确认，请核对终端；不会自动重试。";
const runButton = () => screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement;
const copyButton = () => screen.getByRole("button", { name: "复制代码" });
const alerts = () => screen.queryAllByRole("alert").map(node => node.textContent).join("\n");
function result(request: MarkdownCommandRequest): MarkdownCommandResult {
  return { ...request, status: "submitted", reused: false, terminal: { id: "copy-error-pty",
    requestId: request.requestId, language: request.language,
    projectRoot: request.projectRoot, sessionId: request.sessionId, ...(request.assistantId ? { assistantId: request.assistantId } : {}),
    cwd: request.projectRoot, shell: "sh", pid: 91, state: "running", createdAt: "test", logPath: "test.log" } };
}
beforeEach(() => {
  copy.mockResolvedValue(undefined);
  workbench.mockImplementation(async (_operation: string, request: MarkdownCommandRequest) => result(request));
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: copy } });
  window.addEventListener("reverie:workbench", navigate);
});
afterEach(() => { cleanup(); vi.resetAllMocks(); navigation.length = 0; window.removeEventListener("reverie:workbench", navigate); });

describe.each([
  { projectRoot: "G:/项目 根目录", sessionId: "ordinary" },
  { projectRoot: "G:/项目 根目录", sessionId: "aio", assistantId: "aio" },
] satisfies MarkdownCommandOwner[])("Markdown Copy failure for $sessionId", owner => {
  it("retains the original uncertain Host error when Copy subsequently fails", async () => {
    workbench.mockRejectedValueOnce(new Error("host acknowledgement lost"));
    copy.mockRejectedValueOnce(new Error("clipboard denied"));
    render(<AnswerMarkdown commandOwner={owner}>{markup}</AnswerMarkdown>);
    fireEvent.click(runButton());
    await waitFor(() => expect(alerts()).toContain("host acknowledgement lost"));
    fireEvent.click(copyButton());
    await waitFor(() => expect(alerts()).toContain(clipboardMessage));
    expect(alerts()).toContain(submissionMessage);
    expect(alerts()).toContain("host acknowledgement lost");
    expect(runButton().disabled).toBe(true);
    fireEvent.click(runButton());
    expect(workbench).toHaveBeenCalledExactlyOnceWith("terminal-run-block", { ...owner, language: "sh", code: body, requestId: expect.any(String) });
    expect(navigation).toHaveLength(1);
    expect(screen.queryByText("已提交到用户终端")).toBeNull();
    expect(document.querySelector("pre code")?.textContent).toBe(body);
  });
  it("clears only the Copy error on recovery and retains the uncertain lock through rerender", async () => {
    workbench.mockRejectedValueOnce(new Error("host submission unknown"));
    copy.mockRejectedValueOnce(new Error("clipboard denied"));
    const view = render(<AnswerMarkdown commandOwner={owner}>{markup}</AnswerMarkdown>);
    fireEvent.click(runButton());
    await waitFor(() => expect(alerts()).toContain("host submission unknown"));
    fireEvent.click(copyButton());
    await waitFor(() => expect(alerts()).toContain(clipboardMessage));
    fireEvent.click(copyButton());
    await screen.findByText("已复制");
    view.rerender(<AnswerMarkdown commandOwner={{ ...owner }}>{markup + "\nother text"}</AnswerMarkdown>);
    expect(alerts()).not.toContain(clipboardMessage);
    expect(alerts()).toContain("host submission unknown");
    expect(runButton().disabled).toBe(true);
    fireEvent.click(runButton());
    expect(workbench).toHaveBeenCalledTimes(1);
    expect(copy).toHaveBeenCalledTimes(2);
    expect(copy.mock.calls.every(([value]) => value === body)).toBe(true);
    expect(navigation).toHaveLength(1);
  });
  it("preserves both errors when Copy fails before the pending Host rejection arrives", async () => {
    let reject!: (reason: Error) => void;
    workbench.mockImplementationOnce(() => new Promise((_resolve, fail) => { reject = fail; }));
    copy.mockRejectedValueOnce(new Error("clipboard denied"));
    render(<AnswerMarkdown commandOwner={owner}>{markup}</AnswerMarkdown>);
    fireEvent.click(runButton());
    fireEvent.click(copyButton());
    await waitFor(() => expect(alerts()).toContain(clipboardMessage));
    expect(runButton().getAttribute("aria-busy")).toBe("true");
    await act(async () => reject(new Error("late Host failure")));
    await waitFor(() => expect(alerts()).toContain("late Host failure"));
    expect(alerts()).toContain(clipboardMessage);
    expect(runButton().disabled).toBe(true);
    fireEvent.click(runButton());
    expect(workbench).toHaveBeenCalledTimes(1);
    expect(navigation).toHaveLength(1);
  });
  it("recovers a Copy-only failure without issuing or preventing a later explicit Run", async () => {
    copy.mockRejectedValueOnce(new Error("clipboard denied"));
    render(<AnswerMarkdown commandOwner={owner}>{markup}</AnswerMarkdown>);
    fireEvent.click(copyButton());
    await waitFor(() => expect(alerts()).toContain(clipboardMessage));
    expect(workbench).not.toHaveBeenCalled();
    expect(navigation).toEqual([]);
    expect(runButton().disabled).toBe(false);
    fireEvent.click(copyButton());
    await screen.findByText("已复制");
    expect(screen.queryAllByRole("alert")).toEqual([]);
    expect(workbench).not.toHaveBeenCalled();
    fireEvent.click(runButton());
    await screen.findByText("已提交到用户终端");
    expect(workbench).toHaveBeenCalledTimes(1);
    expect(copy.mock.calls.every(([value]) => value === body)).toBe(true);
    expect(navigation).toHaveLength(2);
  });
});
