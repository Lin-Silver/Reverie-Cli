// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FileChanges } from "./FileChanges";
import { I18nProvider } from "./i18n";

afterEach(() => { cleanup(); vi.useRealTimers(); });
const change = { path: "src/sample.py", operation: "modify", diff: "@@ -1 +1 @@\n-old\n+new", additions: 1, deletions: 1, unavailable: false, truncated: false, timestamp: "" };

describe("file change previews", () => {
  it("clears an old session error when no session is selected", async () => {
    window.reverie = { request: vi.fn().mockRejectedValue(new Error("Old session failed")) } as unknown as typeof window.reverie;
    const view = render(<FileChanges projectRoot="G:/One" sessionId="one" running={false} revision={0} />);
    expect(await screen.findByRole("alert")).toBeTruthy();
    view.rerender(<FileChanges projectRoot="G:/One" sessionId="" running={false} revision={0} />);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("status").textContent).toBe("尚未加载");
    expect(screen.queryByText("暂无文件改动")).toBeNull();
  });

  it("renders the backend diff, supports collapsing files and refresh", async () => {
    const request = vi.fn().mockResolvedValue({ session_id: "one", changes: [change] });
    window.reverie = { request } as unknown as typeof window.reverie;
    const { container } = render(<FileChanges projectRoot="G:/One" sessionId="one" running={false} revision={0} />);
    expect(await screen.findByText("+new")).toBeTruthy();
    expect(container.querySelector(".added")?.textContent).toContain("+new");
    expect(container.querySelector(".removed")?.textContent).toContain("-old");
    expect(screen.getByLabelText("+1 −1")).toBeTruthy();
    expect(container.querySelector("details")?.open).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "刷新改动" }));
    await waitFor(() => expect(request).toHaveBeenCalledTimes(2));
  });

  it("discards stale responses when switching sessions", async () => {
    let finish: (value: unknown) => void = () => {};
    const request = vi.fn().mockImplementation((_action, payload) => payload.sessionId === "one"
      ? new Promise((resolve) => { finish = resolve; })
      : Promise.resolve({ session_id: "two", changes: [], partial: false }));
    window.reverie = { request } as unknown as typeof window.reverie;
    const view = render(<FileChanges projectRoot="G:/One" sessionId="one" running={false} revision={0} />);
    view.rerender(<FileChanges projectRoot="G:/One" sessionId="two" running={false} revision={0} />);
    await act(async () => { finish({ session_id: "one", changes: [change] }); });
    expect(screen.queryByText("+new")).toBeNull();
    expect(screen.getByText("暂无文件改动")).toBeTruthy();
  });

  it("requests the correct project and AiO scope and discards the old workspace's response", async () => {
    let finish: (value: unknown) => void = () => {};
    const request = vi.fn().mockImplementation((_action, payload) => payload.projectRoot === "G:/One"
      ? new Promise((resolve) => { finish = resolve; })
      : Promise.resolve({ session_id: "same", changes: [], partial: false }));
    window.reverie = { request } as unknown as typeof window.reverie;
    const view = render(<FileChanges projectRoot="G:/One" sessionId="same" running={false} revision={0} />);
    view.rerender(<FileChanges projectRoot="G:/Two" assistantId="aio" sessionId="same" running={false} revision={0} />);
    expect(request.mock.calls).toEqual([
      ["getFileChanges", { projectRoot: "G:/One", sessionId: "same" }],
      ["getFileChanges", { projectRoot: "G:/Two", assistantId: "aio", sessionId: "same" }],
    ]);
    await act(async () => { finish({ session_id: "same", changes: [change] }); });
    expect(screen.queryByText("+new")).toBeNull();
  });

  it("refreshes while a model turn is running and stops after completion", async () => {
    vi.useFakeTimers();
    const request = vi.fn().mockResolvedValue({ session_id: "one", changes: [], partial: false });
    window.reverie = { request } as unknown as typeof window.reverie;
    const view = render(<FileChanges projectRoot="G:/One" sessionId="one" running={true} revision={0} />);
    await act(async () => {});
    request.mockResolvedValue({ session_id: "one", changes: [change] });
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(screen.getByText("+new")).toBeTruthy();
    view.rerender(<FileChanges projectRoot="G:/One" sessionId="one" running={false} revision={0} />);
    await act(async () => {});
    const count = request.mock.calls.length;
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(request).toHaveBeenCalledTimes(count);
  });


  it("keeps a pending refresh focusable but inactive and allows one deliberate retry", async () => {
    const user = userEvent.setup();
    let finish!: (value: { session_id: string; changes: typeof change[]; partial?: boolean }) => void;
    const request = vi.fn()
      .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
      .mockResolvedValue({ session_id: "one", changes: [change] });
    window.reverie = { request } as unknown as typeof window.reverie;
    render(<FileChanges projectRoot="G:/OnlyOwnedFixture" sessionId="one" running={false} revision={0} />);
    const button = screen.getByRole("button", { name: "\u5237\u65b0\u6539\u52a8" });
    await user.tab();
    expect(document.activeElement).toBe(button);
    await user.keyboard("{Enter}{Enter}");
    await user.click(button);
    expect(request.mock.calls).toEqual([["getFileChanges", { projectRoot: "G:/OnlyOwnedFixture", sessionId: "one" }]]);
    expect(button.getAttribute("aria-disabled")).toBe("true");
    expect(document.activeElement).toBe(button);

    await act(async () => { finish({ session_id: "one", changes: [], partial: false }); });
    expect(button.getAttribute("aria-disabled")).toBe("false");
    expect(document.activeElement).toBe(button);
    await user.keyboard("{Enter}");
    expect(await screen.findByText("+new")).toBeTruthy();
    expect(request).toHaveBeenCalledTimes(2);
    expect(document.activeElement).toBe(button);
  });

  it("does not let an older view settlement acknowledge a new pending scope", async () => {
    const user = userEvent.setup();
    let finishOld!: (value: { session_id: string; changes: typeof change[]; partial?: boolean }) => void;
    let failNew!: (cause: Error) => void;
    const request = vi.fn()
      .mockImplementationOnce(() => new Promise(resolve => { finishOld = resolve; }))
      .mockImplementationOnce(() => new Promise((_resolve, reject) => { failNew = reject; }))
      .mockResolvedValue({ session_id: "same", changes: [change] });
    window.reverie = { request } as unknown as typeof window.reverie;
    const ui = render(<FileChanges projectRoot="G:/OnlyOwnedFixture" sessionId="same" running={false} revision={0} />);
    const button = screen.getByRole("button", { name: "\u5237\u65b0\u6539\u52a8" });
    button.focus();
    ui.rerender(<FileChanges projectRoot="G:/OtherOwnedFixture" assistantId="aio" sessionId="same" running={false} revision={0} />);
    await act(async () => { finishOld({ session_id: "same", changes: [{ ...change, diff: "+stale-from-old-scope" }] }); });
    expect(screen.queryByText("+stale-from-old-scope")).toBeNull();
    expect(button.getAttribute("aria-disabled")).toBe("true");
    expect(document.activeElement).toBe(button);

    await act(async () => { failNew(new Error("Synthetic preview failure")); });
    expect(screen.getByRole("alert").textContent).toBe("Synthetic preview failure");
    expect(button.getAttribute("aria-disabled")).toBe("false");
    await user.keyboard("{Enter}");
    expect(await screen.findByText("+new")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(request.mock.calls).toEqual([
      ["getFileChanges", { projectRoot: "G:/OnlyOwnedFixture", sessionId: "same" }],
      ["getFileChanges", { projectRoot: "G:/OtherOwnedFixture", sessionId: "same", assistantId: "aio" }],
      ["getFileChanges", { projectRoot: "G:/OtherOwnedFixture", sessionId: "same", assistantId: "aio" }],
    ]);
  });

  it("replaces an old scheduled poll when the user explicitly refreshes", async () => {
    vi.useFakeTimers();
    const request = vi.fn().mockResolvedValue({ session_id: "one", changes: [], partial: false });
    window.reverie = { request } as unknown as typeof window.reverie;
    render(<FileChanges projectRoot="G:/OnlyOwnedFixture" sessionId="one" running={true} revision={0} />);
    await act(async () => {});
    await act(async () => { await vi.advanceTimersByTimeAsync(600); });
    fireEvent.click(screen.getByRole("button", { name: "\u5237\u65b0\u6539\u52a8" }));
    await act(async () => {});
    expect(request).toHaveBeenCalledTimes(2);
    await act(async () => { await vi.advanceTimersByTimeAsync(420); });
    expect(request).toHaveBeenCalledTimes(2);
    await act(async () => { await vi.advanceTimersByTimeAsync(580); });
    expect(request).toHaveBeenCalledTimes(3);
  });

  it("reports first-read errors and pending explicit retries without claiming an empty diff", async () => {
    let fail!: (reason: Error) => void;
    let finish!: (reply: { session_id: string; changes: typeof change[]; partial?: boolean }) => void;
    const request = vi.fn()
      .mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }))
      .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    window.reverie = { request } as unknown as typeof window.reverie;
    render(<FileChanges projectRoot="G:/OwnedFixture" sessionId="one" running={false} revision={0} />);
    const noKnownEmpty = () => {
      expect(screen.queryByText("暂无文件改动")).toBeNull();
      expect(screen.queryByLabelText("+0 −0")).toBeNull();
    };
    expect(screen.getByRole("status").textContent).toBe("正在加载…");
    noKnownEmpty();
    await act(async () => { fail(new Error("Ordinary fixture read failed")); });
    expect(screen.getByRole("alert").textContent).toBe("Ordinary fixture read failed");
    noKnownEmpty();
    const refresh = screen.getByRole("button", { name: "刷新改动" });
    fireEvent.click(refresh);
    fireEvent.click(refresh);
    expect(request).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("status").textContent).toBe("正在加载…");
    noKnownEmpty();
    await act(async () => { finish({ session_id: "one", changes: [], partial: false }); });
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText("暂无文件改动")).toBeTruthy();
    expect(screen.getByLabelText("+0 −0")).toBeTruthy();
  });

  it("marks a previously loaded diff as stale when refreshing fails and replaces it after success", async () => {
    const request = vi.fn().mockResolvedValueOnce({ session_id: "one", changes: [change] })
      .mockRejectedValueOnce(new Error("Ordinary fixture read failed"))
      .mockResolvedValueOnce({ session_id: "one", changes: [], partial: false });
    window.reverie = { request } as unknown as typeof window.reverie;
    render(<I18nProvider language="en-US">
      <FileChanges projectRoot="G:/OwnedFixture" sessionId="one" running={false} revision={0} />
    </I18nProvider>);
    const oldStatus = "Showing the last successful read. The current changes are unconfirmed.";
    expect(await screen.findByText("+new")).toBeTruthy();
    expect(screen.queryByText(oldStatus)).toBeNull();
    const refresh = screen.getByRole("button", { name: "Refresh changes" });
    fireEvent.click(refresh);
    expect((await screen.findByRole("alert")).textContent).toBe("Ordinary fixture read failed");
    expect(screen.getByText(oldStatus)).toBeTruthy();
    expect(screen.getByText("+new")).toBeTruthy();
    expect(screen.queryByText("No file changes yet")).toBeNull();
    fireEvent.click(refresh);
    expect(await screen.findByText("No file changes yet")).toBeTruthy();
    expect(screen.queryByText("+new")).toBeNull();
    expect(screen.queryByText(oldStatus)).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(request).toHaveBeenCalledTimes(3);
  });

});

describe("file change coverage", () => {
  const unknown = "本次未返回文件改动，检查范围未确认。";
  const partialEmpty = "已检查的路径没有净改动；更早的路径未检查。";
  const partialList = "仅显示已检查路径的改动，可能遗漏更早路径。";
  it.each([
    ["absent", {}, unknown],
    ["malformed", { partial: "false" }, unknown],
    ["partial", { partial: true }, partialEmpty],
  ])("does not claim a %s empty result is complete", async (_name, extra, copy) => {
    const request=vi.fn().mockResolvedValue({session_id:"one",changes:[],...extra});
    window.reverie={request} as unknown as typeof window.reverie;
    render(<FileChanges projectRoot="G:/One" sessionId="one" running={false} revision={0}/>);
    expect((await screen.findByText(copy)).textContent).toBe(copy);
    expect(screen.queryByText("暂无文件改动")).toBeNull();
    expect(screen.queryByLabelText("+0 −0")).toBeNull();
    expect(request).toHaveBeenCalledTimes(1);
  });
  it("preserves rows, scope and the original retry behavior", async () => {
    let lateOld!: (value: unknown)=>void;
    const request=vi.fn()
      .mockResolvedValueOnce({session_id:"same",changes:[change],partial:true})
      .mockRejectedValueOnce(new Error("Synthetic refresh failed"))
      .mockResolvedValueOnce({session_id:"same",changes:[change]})
      .mockImplementationOnce(()=>new Promise(resolve=>{lateOld=resolve;}))
      .mockResolvedValueOnce({session_id:"same",changes:[],partial:false});
    window.reverie={request} as unknown as typeof window.reverie;
    const view=render(<FileChanges projectRoot="G:/One" sessionId="same" running={false} revision={0}/>);
    expect(await screen.findByText(partialList)).toBeTruthy();
    expect(screen.getByText("+new")).toBeTruthy();
    const refresh=screen.getByRole("button",{name:"刷新改动"});
    fireEvent.click(refresh);
    expect(await screen.findByText("Synthetic refresh failed")).toBeTruthy();
    expect(screen.getByText("显示上次读取成功的结果；当前改动尚未确认。")).toBeTruthy();
    expect(screen.getByText("+new")).toBeTruthy();
    expect(screen.queryByText(partialList)).toBeNull();
    fireEvent.click(refresh);
    expect(await screen.findByText("已显示返回的改动；检查范围未确认。")).toBeTruthy();
    expect(screen.getByText("+new")).toBeTruthy();
    expect(screen.queryByText(partialList)).toBeNull();
    fireEvent.click(refresh);
    view.rerender(<FileChanges projectRoot="G:/Two" assistantId="aio" sessionId="same" running={false} revision={0}/>);
    expect(await screen.findByText("暂无文件改动")).toBeTruthy();
    expect(screen.getByLabelText("+0 −0")).toBeTruthy();
    await act(async()=>{lateOld({session_id:"same",changes:[change],partial:true});});
    expect(screen.queryByText(partialList)).toBeNull();
    expect(screen.queryByText("+new")).toBeNull();
    expect(screen.getByText("暂无文件改动")).toBeTruthy();
    expect(request).toHaveBeenCalledTimes(5);
  });
});
