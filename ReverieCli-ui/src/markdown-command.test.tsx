// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import { I18nProvider } from "./i18n";
import { replyCommandOwner, type MarkdownCommandRequest, type MarkdownCommandResult } from "./markdown-command";

const owner = { projectRoot: "G:/项目 根目录", sessionId: "reply-session", assistantId: "aio" as const };
const fence = (body: string, language = "sh") => "```" + language + "\n" + body + "\n```";
const workbench = vi.fn();
const copy = vi.fn();
const nav: unknown[] = [];
const navigate = (event: Event) => nav.push((event as CustomEvent).detail);
function result(request: MarkdownCommandRequest): MarkdownCommandResult {
  return { ...request, status: "submitted", reused: false, terminal: { id: "selected-pty",
    requestId: request.requestId, language: request.language,
    projectRoot: request.projectRoot, sessionId: request.sessionId, ...(request.assistantId ? { assistantId: request.assistantId } : {}), cwd: request.projectRoot, shell: "sh",
    pid: 123, state: "running", createdAt: "test", logPath: "test.log" } };
}
beforeEach(() => {
  workbench.mockImplementation(async (_operation: string, request: MarkdownCommandRequest) => result(request));
  copy.mockResolvedValue(undefined);
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: copy } });
  window.addEventListener("reverie:workbench", navigate);
});
afterEach(() => { cleanup(); vi.resetAllMocks(); nav.length = 0; window.removeEventListener("reverie:workbench", navigate); });

describe("Markdown command blocks", () => {
  it.each(["bash", "sh", "powershell", "pwsh", "cmd", "bat", "python", "py", "javascript", "js"])("offers labelled %s blocks an explicit Run and Copy", label => {
    render(<AnswerMarkdown commandOwner={owner}>{fence("hello", label)}</AnswerMarkdown>);
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(false);
    expect(screen.getByRole("button", { name: "复制代码" }).getAttribute("title")).toBe("复制代码");
    expect(workbench).not.toHaveBeenCalled();
  });
  it.each(["", "text", "json", "typescript", "shell", "constructor", "__proto__"])("never guesses a runner for %s", label => {
    render(<AnswerMarkdown commandOwner={owner}>{fence("echo dangerous-looking; python x.py", label)}</AnswerMarkdown>);
    expect(screen.getByRole("button", { name: "复制代码" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "运行命令" })).toBeNull();
    expect(workbench).not.toHaveBeenCalled();
  });
  it("copies and submits only the selected exact Unicode / CRLF body", async () => {
    const body = "print(\"中文 \\\\ 路径\")\r\n\r\nprint('第二行')\r\n";
    render(<AnswerMarkdown commandOwner={owner}>{"explanation\r\n\r\n```python\r\n" + body + "```\r\n\r\n" + fence("echo other")}</AnswerMarkdown>);
    const block = screen.getAllByRole("group", { name: "代码块操作" })[0];
    fireEvent.click(within(block).getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenCalledWith(body));
    expect(workbench).not.toHaveBeenCalled();
    fireEvent.click(within(block).getByRole("button", { name: "运行命令" }));
    await screen.findByText("已提交到用户终端");
    expect(workbench).toHaveBeenCalledExactlyOnceWith("terminal-run-block", { ...owner, code: body, language: "python", requestId: expect.any(String) });
    expect((nav[1] as {terminalSelection:{terminal:{id:string}}}).terminalSelection.terminal.id).toBe("selected-pty");
    expect(document.querySelector("code")?.hasAttribute("data-command-body")).toBe(false);
  });
  it.each(["```sh\necho a", "```sh\necho a\n``", "````sh\necho a\n```", "```sh\necho a\n    ```", "```sh\necho a\n``` trailing", "~~~sh\necho a\n```"])("requires a real closing fence: %s", content => {
    const view = render(<AnswerMarkdown streaming commandOwner={owner}>{content}</AnswerMarkdown>);
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(true);
    view.rerender(<AnswerMarkdown commandOwner={owner}>{content}</AnswerMarkdown>);
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(true);
    expect(workbench).not.toHaveBeenCalled();
  });
  it.each([
    ["> ```sh\n> echo \"引用\"\n> ```", "echo \"引用\"\n"],
    ["- ```sh\n  echo '列表'\n  ```", "echo '列表'\n"],
    ["  ~~~python\n    print(1)\n  ~~~~", "  print(1)\n"],
    ["````sh\necho a\n```\n````", "echo a\n```\n"],
  ])("honours nested/tilde fences without copying container syntax or enabling a live code block", async (content, body) => {
    const view = render(<AnswerMarkdown streaming commandOwner={owner}>{content}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenCalledWith(body));
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(true);
    view.rerender(<AnswerMarkdown commandOwner={owner}>{content}</AnswerMarkdown>);
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(false);
    expect(workbench).not.toHaveBeenCalled();
  });

  it("keeps a closed block disabled until its live answer actually ends", async () => {
    const body = "Write-Output 'OWNED_STREAM_TEST'";
    const complete = fence(body, "powershell") + "\n\nTrailing streamed prose.";
    const reactive = (text: string, streaming: boolean) => <>
      <AnswerMarkdown commandOwner={owner}>{fence("echo earlier saved answer")}</AnswerMarkdown>
      <AnswerMarkdown streaming={streaming} commandOwner={owner}>{text}</AnswerMarkdown>
    </>;
    const view = render(reactive(fence(body, "powershell").slice(0, -3), true));
    const runButtons = () => screen.getAllByRole<HTMLButtonElement>("button", { name: "运行命令" });
    let [previous, live] = runButtons();
    expect(previous.disabled).toBe(false);
    expect(live.disabled).toBe(true);
    expect(live.title).toBe("代码块尚未完成");

    view.rerender(reactive(complete, true));
    [previous, live] = runButtons();
    expect(previous.disabled).toBe(false);
    expect(live.disabled).toBe(true);
    expect(live.title).toBe("请等回复结束再运行");
    fireEvent.click(screen.getAllByRole("button", { name: "复制代码" })[1]);
    await waitFor(() => expect(copy).toHaveBeenCalledWith(body + "\n"));
    expect(workbench).not.toHaveBeenCalled();
    expect(nav).toEqual([]);

    view.rerender(reactive(complete, false));
    [previous, live] = runButtons();
    expect(previous.disabled).toBe(false);
    expect(live.disabled).toBe(false);
    expect(workbench).not.toHaveBeenCalled();
    expect(nav).toEqual([]);
    await userEvent.setup().click(live);
    await screen.findByText("已提交到用户终端");
    expect(workbench).toHaveBeenCalledExactlyOnceWith("terminal-run-block", { ...owner, code: body + "\n", language: "powershell", requestId: expect.any(String) });
  });


  it("never submits during streamed append, completion, copy, rerender, history or a cold remount", async () => {
    const view = render(<AnswerMarkdown streaming commandOwner={owner}>{"```sh\necho"}</AnswerMarkdown>);
    view.rerender(<AnswerMarkdown streaming commandOwner={owner}>{fence("echo completed") + "\ntrailing text"}</AnswerMarkdown>);
    view.rerender(<AnswerMarkdown commandOwner={owner}>{fence("echo completed")}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenCalledTimes(1));
    view.unmount();
    render(<AnswerMarkdown commandOwner={owner}>{fence("echo completed")}</AnswerMarkdown>);
    expect(workbench).not.toHaveBeenCalled(); expect(nav).toEqual([]);
  });
  it("allows one submission while pending; subsequent explicit activation has a new ID", async () => {
    let finish!: (value: MarkdownCommandResult) => void;
    workbench.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const view = render(<AnswerMarkdown commandOwner={owner}>{fence("echo once")}</AnswerMarkdown>);
    const button = screen.getByRole("button", { name: "运行命令" });
    fireEvent.click(button); fireEvent.click(button);
    view.rerender(<AnswerMarkdown commandOwner={{ ...owner }}>{fence("echo once") + "\nmore"}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
    expect(workbench).toHaveBeenCalledTimes(1);
    await act(async () => finish(result(workbench.mock.calls[0][1])));
    fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
    await waitFor(() => expect(workbench).toHaveBeenCalledTimes(2));
    expect(workbench.mock.calls[1][1].requestId).not.toBe(workbench.mock.calls[0][1].requestId);
  });
  it("retains uncertain Host failure and refuses a duplicate retry", async () => {
    workbench.mockRejectedValue(new Error("shell unavailable"));
    const view = render(<AnswerMarkdown commandOwner={owner}>{fence("echo once")}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
    expect((await screen.findByRole("alert")).textContent).toContain("shell unavailable");
    view.rerender(<AnswerMarkdown commandOwner={owner}>{fence("echo once") + "\nmore"}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
    expect(workbench).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("已提交到用户终端")).toBeNull();
    expect(screen.getByRole("button", { name: "复制代码" })).toBeTruthy();
  });
  it("keeps the captured owner and suppresses stale navigation on a switch", async () => {
    let finish!: (value: MarkdownCommandResult) => void;
    workbench.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
    const view = render(<AnswerMarkdown commandOwner={owner}>{fence("echo old")}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
    const request = workbench.mock.calls[0][1];
    view.rerender(<AnswerMarkdown commandOwner={{ ...owner, sessionId: "new-session" }}>{fence("echo new")}</AnswerMarkdown>);
    await act(async () => finish(result(request)));
    expect(request).toMatchObject(owner); expect(nav).toHaveLength(1);
    expect(screen.queryByText("已提交到用户终端")).toBeNull();
  });
  it("rejects a cross-owner result without claiming submission success", async () => {
    workbench.mockImplementation(async (_: string, request: MarkdownCommandRequest) => ({ ...result(request), sessionId: "other" }));
    render(<AnswerMarkdown commandOwner={owner}>{fence("echo owner")}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
    expect((await screen.findByRole("alert")).textContent).toContain("命令提交结果与回复归属不一致");
    expect(nav).toHaveLength(1);
  });
  it("does not grant Run to arbitrary Markdown consumers; missing reply owner stays visible", () => {
    const view = render(<AnswerMarkdown>{fence("echo copied")}</AnswerMarkdown>);
    expect(screen.queryByRole("button", { name: "运行命令" })).toBeNull();
    view.rerender(<AnswerMarkdown commands>{fence("echo copied")}</AnswerMarkdown>);
    expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("此回复的项目或会话不可用")).toBeTruthy();
  });
  it("supports native Enter/Space activation and English names", async () => {
    const user = userEvent.setup();
    render(<I18nProvider language="en-US"><AnswerMarkdown commandOwner={owner}>{fence("echo keyboard")}</AnswerMarkdown></I18nProvider>);
    const run = screen.getByRole("button", { name: "Run command" });
    run.focus(); await user.keyboard("{Enter}");
    await screen.findByText("Submitted to user terminal");
    await user.keyboard(" " );
    await waitFor(() => expect(workbench).toHaveBeenCalledTimes(2));
    expect(document.activeElement).toBe(run);
  });
  it("keeps copy failures visible without executing or changing code", async () => {
    copy.mockRejectedValue(new Error("clipboard denied"));
    render(<AnswerMarkdown commandOwner={owner}>{fence("echo original")}</AnswerMarkdown>);
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await screen.findByRole("alert");
    expect(document.querySelector("pre code")?.textContent).toBe("echo original\n");
    expect(workbench).not.toHaveBeenCalled();
  });
});

describe("reply owner binding", () => {
  it("uses stored reply metadata and refuses a changed project/session/assistant", () => {
    const session = { id: owner.sessionId, metadata: { workspace_path: owner.projectRoot, assistant_id: "aio" } };
    expect(replyCommandOwner(session, owner)).toEqual(owner);
    expect(replyCommandOwner(session, { ...owner, projectRoot: "G:/other" })).toBeUndefined();
    expect(replyCommandOwner(session, { ...owner, sessionId: "other" })).toBeUndefined();
    expect(replyCommandOwner(session, { ...owner, assistantId: undefined })).toBeUndefined();
    expect(replyCommandOwner({ id: owner.sessionId, metadata: {} }, owner)).toBeUndefined();
    expect(replyCommandOwner(null, owner)).toBeUndefined();
  });
});

it("keeps a definitely unstarted command available for an explicit retry without replaying automatically", async () => {
  workbench.mockImplementationOnce(async (_operation: string, request: MarkdownCommandRequest) => ({
    ...owner, requestId: request.requestId, language: request.language, status: "not-started", error: "No available interpreter for python on PATH.",
  }));
  render(<AnswerMarkdown commandOwner={owner}>{fence("print('explicit retry')", "python")}</AnswerMarkdown>);
  fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
  expect((await screen.findByRole("alert")).textContent).toBe("No available interpreter for python on PATH.");
  expect((screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement).disabled).toBe(false);
  expect(screen.queryByText("已提交到用户终端")).toBeNull();
  expect(workbench).toHaveBeenCalledTimes(1);expect(nav).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "运行命令" }));
  await screen.findByText("已提交到用户终端");
  expect(workbench).toHaveBeenCalledTimes(2);
  expect(workbench.mock.calls[0][1].requestId).not.toBe(workbench.mock.calls[1][1].requestId);
});
