// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";
import type { MarkdownCommandOwner, MarkdownCommandRequest, MarkdownCommandResult } from "./markdown-command";

const owner = { projectRoot: "G:/项目 根目录", sessionId: "reply-session", assistantId: "aio" as const };
const fence = "```sh\necho once\n```";
const workbench = vi.fn();
const copy = vi.fn();
const navigation: unknown[] = [];
const navigate = (event: Event) => navigation.push((event as CustomEvent).detail);
const viewFor = (current?: MarkdownCommandOwner) => <AnswerMarkdown commands commandOwner={current}>{fence}</AnswerMarkdown>;
const button = () => screen.getByRole("button", { name: "运行命令" }) as HTMLButtonElement;
function result(request: MarkdownCommandRequest): MarkdownCommandResult {
  return { ...request, status: "submitted", reused: false, terminal: { id: "selected-pty",
    requestId: request.requestId, language: request.language,
    projectRoot: request.projectRoot, sessionId: request.sessionId, ...(request.assistantId ? { assistantId: request.assistantId } : {}),
    cwd: request.projectRoot, shell: "sh", pid: 123, state: "running", createdAt: "test", logPath: "test.log" } };
}
beforeEach(() => {
  workbench.mockImplementation(async (_operation: string, request: MarkdownCommandRequest) => result(request));
  copy.mockResolvedValue(undefined);
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: copy } });
  window.addEventListener("reverie:workbench", navigate);
});
afterEach(() => { cleanup(); vi.resetAllMocks(); navigation.length = 0; window.removeEventListener("reverie:workbench", navigate); });

describe("Markdown command owner transitions", () => {
  it("retains a pending submission through temporary owner unavailability", async () => {
    let finish!: (value: MarkdownCommandResult) => void;
    workbench.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const view = render(viewFor(owner));
    const original = button();
    fireEvent.click(original);
    const request = workbench.mock.calls[0][1];
    view.rerender(viewFor());
    expect(button().disabled).toBe(true);
    view.rerender(viewFor({ ...owner }));
    expect(button().disabled).toBe(true);
    expect(button().getAttribute("aria-busy")).toBe("true");
    expect(button()).toBe(original);
    fireEvent.click(button());
    expect(workbench).toHaveBeenCalledTimes(1);
    await act(async () => finish(result(request)));
    await screen.findByText("已提交到用户终端");
    expect(navigation).toHaveLength(2);
    fireEvent.click(button());
    await waitFor(() => expect(workbench).toHaveBeenCalledTimes(2));
    expect(workbench.mock.calls[1][1].requestId).not.toBe(request.requestId);
  });
  it("retains an uncertain error and Copy after cancelling an owner transition", async () => {
    workbench.mockRejectedValue(new Error("host reply lost"));
    const view = render(viewFor(owner));
    fireEvent.click(button());
    expect((await screen.findByRole("alert")).textContent).toContain("host reply lost");
    view.rerender(viewFor());
    view.rerender(viewFor({ ...owner }));
    expect(button().disabled).toBe(true);
    expect(screen.getByRole("alert").textContent).toContain("host reply lost");
    fireEvent.click(button());
    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));
    await waitFor(() => expect(copy).toHaveBeenCalledWith("echo once\n"));
    expect(workbench).toHaveBeenCalledTimes(1);
    expect(navigation).toHaveLength(1);
  });
  it("keeps a late uncertain rejection when the current owner is unavailable", async () => {
    let fail!: (reason: Error) => void;
    workbench.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
    const view = render(viewFor(owner));
    fireEvent.click(button());
    view.rerender(viewFor());
    await act(async () => fail(new Error("late host rejection")));
    view.rerender(viewFor(owner));
    expect(button().disabled).toBe(true);
    expect((await screen.findByRole("alert")).textContent).toContain("late host rejection");
    expect(workbench).toHaveBeenCalledTimes(1);
    expect(navigation).toHaveLength(1);
  });
  it("suppresses late navigation while unavailable without resubmitting on return", async () => {
    let finish!: (value: MarkdownCommandResult) => void;
    workbench.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const view = render(viewFor(owner));
    fireEvent.click(button());
    const request = workbench.mock.calls[0][1];
    view.rerender(viewFor());
    await act(async () => finish(result(request)));
    expect(navigation).toHaveLength(1);
    view.rerender(viewFor(owner));
    expect(navigation).toHaveLength(1);
    expect(workbench).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("已提交到用户终端")).toBeNull();
    expect(button().disabled).toBe(false);
  });
  it("preserves pending state when an equivalent Windows owner returns", async () => {
    let finish!: (value: MarkdownCommandResult) => void;
    workbench.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const view = render(viewFor(owner));
    fireEvent.click(button());
    const request = workbench.mock.calls[0][1];
    view.rerender(viewFor());
    view.rerender(viewFor({ sessionId: owner.sessionId, assistantId: owner.assistantId, projectRoot: "g:\\项目 根目录\\" }));
    expect(button().disabled).toBe(true);
    fireEvent.click(button());
    expect(workbench).toHaveBeenCalledTimes(1);
    await act(async () => finish(result(request)));
    await screen.findByText("已提交到用户终端");
    expect(navigation).toHaveLength(2);
    expect(workbench).toHaveBeenCalledTimes(1);
  });
  it.each([
    { ...owner, projectRoot: "G:/other project" },
    { ...owner, sessionId: "other-session" },
    { projectRoot: owner.projectRoot, sessionId: owner.sessionId },
  ])("keeps a real owner change independent with the same body: %j", async next => {
    let finish!: (value: MarkdownCommandResult) => void;
    workbench.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const view = render(viewFor(owner));
    fireEvent.click(button());
    const request = workbench.mock.calls[0][1];
    view.rerender(viewFor());
    view.rerender(viewFor(next));
    expect(button().disabled).toBe(false);
    await act(async () => finish(result(request)));
    expect(navigation).toHaveLength(1);
    expect(screen.queryByText("已提交到用户终端")).toBeNull();
    fireEvent.click(button());
    await waitFor(() => expect(workbench).toHaveBeenCalledTimes(2));
    expect(workbench.mock.calls[1][1]).toMatchObject(next);
  });
});
