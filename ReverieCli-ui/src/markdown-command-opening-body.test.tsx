// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import type { MarkdownCommandOwner, MarkdownCommandRequest, MarkdownCommandResult } from "./markdown-command";

const workbench = vi.fn();
const copy = vi.fn();
const navigation: unknown[] = [];
const navigate = (event: Event) => navigation.push((event as CustomEvent).detail);
function result(request: MarkdownCommandRequest): MarkdownCommandResult {
  return { ...request, status: "submitted", reused: false, terminal: { id: "opening-body-pty",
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
] satisfies MarkdownCommandOwner[])("streamed command body for $sessionId", owner => {
  it.each([
    ["LF", "```sh\n"],
    ["CRLF", "```sh\r\n"],
    ["CR", "```sh\r"],
    ["quote LF", "> ```sh\n> "],
    ["quote CRLF", "> ```sh\r\n> "],
    ["list LF", "- ```sh\n  "],
  ])("copies an empty body after only the %s opening fence", async (_name, markup) => {
    const view = render(<AnswerMarkdown streaming commandOwner={owner}>{markup}</AnswerMarkdown>);
    const run = screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement;
    expect(run.disabled).toBe(true);
    fireEvent.click(run);
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenCalledExactlyOnceWith(""));
    view.rerender(<AnswerMarkdown commandOwner={owner}>{markup}</AnswerMarkdown>);
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(true);
    expect(workbench).not.toHaveBeenCalled();
    expect(navigation).toEqual([]);
  });
  it.each(["\n", "\r\n", "\r"])("preserves a real blank body line through completion (%j)", async ending => {
    const opening = "```sh" + ending;
    const view = render(<AnswerMarkdown streaming commandOwner={owner}>{opening + ending}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenLastCalledWith(ending));
    view.rerender(<AnswerMarkdown commandOwner={owner}>{opening + ending + "```"}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenCalledTimes(2));
    expect(copy).toHaveBeenLastCalledWith(ending);
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(true);
    expect(workbench).not.toHaveBeenCalled();
    expect(navigation).toEqual([]);
  });
  it("keeps the appended Unicode script exact and submits only on explicit completion activation", async () => {
    const opening = "```sh\r\n";
    const body = "printf '%s' '中文 \\ path'\r\n\r\n";
    const view = render(<AnswerMarkdown streaming commandOwner={owner}>{opening}</AnswerMarkdown>);
    view.rerender(<AnswerMarkdown streaming commandOwner={owner}>{opening + body}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenCalledExactlyOnceWith(body));
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(true);
    view.rerender(<AnswerMarkdown commandOwner={owner}>{opening + body + "```"}</AnswerMarkdown>);
    expect(workbench).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
    await screen.findByText("已提交到用户终端");
    expect(workbench).toHaveBeenCalledExactlyOnceWith("terminal-run-block", { ...owner, language: "sh", code: body, requestId: expect.any(String) });
    expect(navigation).toHaveLength(2);
  });
});
