// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { BrowserPanelCommand, PanelTab } from "../electron/desktop-browser";
import { BrowserPanel } from "./BrowserPanel";

const root = "C:/browser-panel-fixture", sessionId = "fixture-session";
const first = { id:"a", title:"First", url:"http://fixture.test/a", busy:false, canGoBack:true, canGoForward:false } satisfies PanelTab;
const second = { ...first, id:"b", title:"Second", url:"http://fixture.test/b" } satisfies PanelTab;
const resize = () => window.dispatchEvent(new Event("resize"));

function pending<T>() {
  let resolve!: (value: T) => void, reject!: (reason: Error) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}
function install(handle: (command: BrowserPanelCommand, session: string) => Promise<unknown> | undefined) {
  let notify: (() => void) | undefined;
  const browserPanel = vi.fn((project: string, session: string, command: BrowserPanelCommand) => {
    expect(project).toBe(root);
    return handle(command, session) ?? Promise.resolve(command.operation === "list" ? [first, second] : []);
  });
  vi.stubGlobal("reverie", { browserPanel, onEvent(fn: (event: {type:string}) => void) {
    notify = () => fn({ type:"browser.tabsChanged" });
    return () => { notify = undefined; };
  } });
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    x:0, y:0, top:0, left:0, bottom:100, right:100, width:100, height:100, toJSON:() => ({}),
  });
  return { browserPanel, tabsChanged:() => notify?.() };
}
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it("ignores a superseded tab-list failure after the new list is shown", async () => {
  const stale = pending<PanelTab[]>();
  let lists = 0;
  const { tabsChanged } = install(command => command.operation === "list" && ++lists === 1 ? stale.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  await act(async () => { tabsChanged(); });
  await screen.findByText("First");
  await act(async () => stale.reject(new Error("outdated list")));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("replaces a tab-list error with the normal empty state after a successful refresh", async () => {
  let lists = 0;
  const { tabsChanged } = install(command => command.operation !== "list" ? undefined :
    ++lists === 1 ? Promise.reject(new Error("cannot list tabs")) : Promise.resolve([]));
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  expect((await screen.findByRole("alert")).textContent).toContain("cannot list tabs");
  await act(async () => { tabsChanged(); });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText("此会话尚无浏览器标签页。")).toBeTruthy();
});

it("keeps a navigation error through a resize and clears it on a successful retry", async () => {
  let reloads = 0;
  install(command => command.operation === "reload" && ++reloads === 1 ? Promise.reject(new Error("reload failed")) : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const reload = await screen.findByRole("button", { name:"重新加载" });
  await act(async () => fireEvent.click(reload));
  expect(screen.getByRole("alert").textContent).toContain("reload failed");
  await act(async () => { resize(); });
  expect(screen.getByRole("alert").textContent).toContain("reload failed");
  await act(async () => fireEvent.click(reload));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("does not display an old navigation rejection after changing tabs", async () => {
  const request = pending<unknown>();
  install(command => command.operation === "reload" ? request.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const reload = await screen.findByRole("button", { name:"重新加载" });
  await act(async () => fireEvent.click(reload));
  await act(async () => fireEvent.change(screen.getByRole("combobox"), { target:{ value:"b" } }));
  await act(async () => request.reject(new Error("outdated navigation")));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("clears previous tabs on a conversation change while the new list is pending", async () => {
  const next = pending<PanelTab[]>();
  const { browserPanel } = install((command, session) => command.operation === "list" && session === "next" ? next.promise : undefined);
  const view = render(<BrowserPanel root={root} sessionId={sessionId}/>);
  await screen.findByText("First");
  view.rerender(<BrowserPanel root={root} sessionId="next"/>);
  expect(screen.queryByText("First")).toBeNull();
  expect(browserPanel).not.toHaveBeenCalledWith(root,"next",expect.objectContaining({operation:"show",tab:"a"}));
  await act(async () => next.resolve([{ ...second, title:"New conversation" }]));
  expect(await screen.findByText("New conversation")).toBeTruthy();
});

it("ignores an older placement failure when a newer position succeeds", async () => {
  const stale = pending<unknown>();
  let shows = 0;
  install(command => command.operation === "show" && ++shows === 1 ? stale.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  await screen.findByText("First");
  await act(async () => { resize(); });
  await act(async () => stale.reject(new Error("outdated bounds")));
  expect(screen.queryByRole("alert")).toBeNull();
});


it("keeps keyboard focus on temporarily busy history without enabling missing history", async () => {
  let tabs: PanelTab[] = [first, second];
  const { browserPanel, tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs) : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const back = await screen.findByRole<HTMLButtonElement>("button", { name:"后退" });
  const forward = screen.getByRole<HTMLButtonElement>("button", { name:"前进" });
  back.focus();
  await act(async () => { tabs = [{...first,busy:true},second]; tabsChanged(); });
  expect(back.disabled).toBe(false);
  expect(back.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(back);
  expect(forward.disabled).toBe(true);
  await act(async () => fireEvent.click(back));
  expect(browserPanel).not.toHaveBeenCalledWith(root,sessionId,{operation:"back",tab:"a"});
  await act(async () => { tabs = [first,second]; tabsChanged(); });
  expect(back.hasAttribute("aria-disabled")).toBe(false);
  expect(document.activeElement).toBe(back);
  await act(async () => { tabs = []; tabsChanged(); });
  expect(screen.queryByRole("button",{name:"后退"})).toBeNull();
  expect(screen.getByText("此会话尚无浏览器标签页。")).toBeTruthy();
});

it("does not dispatch another navigation for a tab with an outstanding history request", async () => {
  const inFlight = pending<unknown>(), closing = pending<unknown>();
  let firstCall = true;
  const { browserPanel } = install(command => {
    if(command.operation === "list") return Promise.resolve([{...first,canGoForward:true},second]);
    if(command.operation === "close" && command.tab === "a") return closing.promise;
    if(command.operation === "back" && command.tab === "a" && firstCall) {
      firstCall = false;
      return inFlight.promise;
    }
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const back = await screen.findByRole("button", { name:"后退" });
  const forward = screen.getByRole("button", { name:"前进" });
  const reload = screen.getByRole("button", { name:"重新加载" });
  const navigation = () => browserPanel.mock.calls.map(([, , command])=>command)
    .filter(command => command.operation === "back" || command.operation === "forward" || command.operation === "reload");
  await act(async () => {
    fireEvent.click(back); fireEvent.click(back); fireEvent.click(forward); fireEvent.click(reload);
  });
  expect(navigation()).toEqual([{operation:"back",tab:"a"}]);
  await act(async () => fireEvent.click(screen.getByRole("button",{name:"关闭标签页"})));
  expect(browserPanel).toHaveBeenCalledWith(root,sessionId,{operation:"close",tab:"a"});
  await act(async () => fireEvent.change(screen.getByRole("combobox"), { target:{ value:"b" } }));
  await act(async () => fireEvent.click(back));
  expect(navigation()).toEqual([{operation:"back",tab:"a"},{operation:"back",tab:"b"}]);
  await act(async () => { inFlight.resolve([]); });
  await act(async () => fireEvent.change(screen.getByRole("combobox"), { target:{ value:"a" } }));
  await act(async () => fireEvent.click(back));
  expect(navigation()).toEqual([{operation:"back",tab:"a"},{operation:"back",tab:"b"}]);
  // Unlike a successful close, a rejected Close leaves A available for a new user action.
  await act(async () => closing.reject(new Error("Close could not complete.")));
  expect(screen.getByRole("alert").textContent).toContain("Close could not complete.");
  await act(async () => fireEvent.click(back));
  expect(navigation()).toEqual([{operation:"back",tab:"a"},{operation:"back",tab:"b"},{operation:"back",tab:"a"}]);
  expect(screen.queryByRole("alert")).toBeNull();
});


it("announces the pending initial tab list before publishing a confirmed empty state", async () => {
  const request = pending<PanelTab[]>();
  const { browserPanel } = install(command => command.operation === "list" ? request.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  expect(screen.getByRole("status").textContent).toBe("正在加载…");
  expect(screen.queryByText("此会话尚无浏览器标签页。")).toBeNull();
  await act(async () => request.resolve([]));
  expect(screen.getByRole("status").textContent).toBe("此会话尚无浏览器标签页。");
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(["list"]);
});

it("shows list failure alone, then a loading state and empty state on the next refresh", async () => {
  const retry = pending<PanelTab[]>();
  let lists = 0;
  const { tabsChanged } = install(command => command.operation !== "list" ? undefined
    : ++lists === 1 ? Promise.reject(new Error("list could not load")) : retry.promise);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  expect((await screen.findByRole("alert")).textContent).toContain("list could not load");
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.queryByText("此会话尚无浏览器标签页。")).toBeNull();
  await act(async () => { tabsChanged(); });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("status").textContent).toBe("正在加载…");
  await act(async () => retry.resolve([]));
  expect(screen.getByRole("status").textContent).toBe("此会话尚无浏览器标签页。");
});

it("keeps the latest empty state when an older list request finishes last", async () => {
  const initial = pending<PanelTab[]>(), latest = pending<PanelTab[]>();
  let lists = 0;
  const { tabsChanged } = install(command => command.operation === "list" ? (++lists === 1 ? initial : latest).promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  await act(async () => { tabsChanged(); });
  await act(async () => latest.resolve([]));
  await act(async () => initial.resolve([first]));
  expect(screen.getByRole("status").textContent).toBe("此会话尚无浏览器标签页。");
  expect(screen.queryByRole("combobox")).toBeNull();
});

it("keeps the current tab selector and its focus during a list refresh", async () => {
  const update = pending<PanelTab[]>();
  let lists = 0;
  const { browserPanel, tabsChanged } = install(command => command.operation === "list" && ++lists === 2 ? update.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const selector = await screen.findByRole("combobox");
  selector.focus();
  await act(async () => { tabsChanged(); });
  expect(screen.getByRole("combobox")).toBe(selector);
  expect(document.activeElement).toBe(selector);
  expect(screen.queryByRole("status")).toBeNull();
  await act(async () => update.resolve([first, second]));
  expect(document.activeElement).toBe(selector);
  expect(browserPanel.mock.calls.some(([, , command]) => command.operation === "hide")).toBe(false);
});



it("uses the received summary URL for blank titles and keeps the full selected title readable", async () => {
  const fullTitle = "《汉语资料与研究说明》".repeat(18) + " 第三册 <校订> 📖";
  const blank = { ...first, id: "blank", title: " \n\t ", url: "https://fixture.invalid/readme" };
  const long = { ...first, id: "long", title: fullTitle };
  const unnamed = { ...first, id: "unnamed", title: " ", url: " " };
  install(command => command.operation === "list" ? Promise.resolve([blank, long, unnamed]) : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId} />);
  const selector = await screen.findByRole("combobox", { name: "浏览器标签页" });
  expect(screen.getByRole("option", { name: blank.url })).toBeTruthy();
  expect(screen.getByRole("option", { name: fullTitle }).textContent).toBe(fullTitle);
  expect(screen.getByRole("option", { name: "浏览器标签页" })).toBeTruthy();
  expect(selector.getAttribute("title")).toBe(blank.url);
  await act(async () => fireEvent.change(selector, { target: { value: "long" } }));
  expect(selector.getAttribute("title")).toBe(fullTitle);
});

it("gives visually identical tab titles distinct names without changing their tab identities", async () => {
  const tabs = [
    { ...first, title: "使用指南 第三册" },
    { ...second, title: " 使用指南  第三册 " },
    { ...first, id: "reserved", title: "使用指南 第三册 · 1" },
  ];
  const { browserPanel } = install(command => command.operation === "list" ? Promise.resolve(tabs) : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId} />);
  const selector = await screen.findByRole("combobox", { name: "浏览器标签页" });
  expect(screen.getAllByRole("option").map(option => option.textContent)).toEqual([
    "使用指南 第三册 · 2",
    "使用指南 第三册 · 3",
    "使用指南 第三册 · 1",
  ]);
  await act(async () => fireEvent.change(selector, { target: { value: second.id } }));
  expect((selector as HTMLSelectElement).value).toBe(second.id);
  expect(selector.getAttribute("title")).toBe("使用指南 第三册 · 3");
  expect(browserPanel).toHaveBeenCalledWith(root, sessionId, expect.objectContaining({ operation: "show", tab: second.id }));
  expect(browserPanel.mock.calls.some(([, , c]) => ["back", "forward", "reload", "close"].includes(c.operation))).toBe(false);
});


it.each([
  { result:"success", order:"before" },
  { result:"failure", order:"before" },
  { result:"success", order:"after" },
  { result:"failure", order:"after" },
])("ignores closed-panel list $result received $order the reopened list", async ({result,order}) => {
  const obsolete = pending<PanelTab[]>();
  const reopened = pending<PanelTab[]>();
  let lists = 0;
  const { browserPanel, tabsChanged } = install(command => {
    if (command.operation !== "list") return;
    switch (++lists) {
      case 1: return Promise.resolve([first]);
      case 2: return obsolete.promise;
      case 3: return reopened.promise;
      default: throw new Error("unexpected extra list");
    }
  });
  // Workbench conditionally mounts the panel, even for the same session on reopen.
  const panel = (open: boolean) => <>{open && <BrowserPanel root={root} sessionId={sessionId}/>}</>;
  const view = render(panel(true));
  expect(await screen.findByRole("option",{name:"First"})).toBeTruthy();
  await act(async () => tabsChanged());
  expect(lists).toBe(2);

  view.rerender(panel(false));
  expect(screen.queryByRole("combobox")).toBeNull();
  await act(async () => tabsChanged());
  expect(lists).toBe(2);

  view.rerender(panel(true));
  const expectPending = () => {
    expect(screen.getByRole("status").textContent).toBe("\u6b63\u5728\u52a0\u8f7d\u2026");
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  };
  expect(lists).toBe(3);
  expectPending();
  const settleObsolete = () => act(async () => {
    if (result === "success") obsolete.resolve([{...first, title:"Outdated"}]);
    else obsolete.reject(new Error("outdated result"));
  });
  if (order === "before") {
    await settleObsolete();
    expectPending();
  }
  await act(async () => reopened.resolve([{...second, title:"Reopened"}]));
  const select = screen.getByRole<HTMLSelectElement>("combobox",{name:"\u6d4f\u89c8\u5668\u6807\u7b7e\u9875"});
  if (order === "after") await settleObsolete();
  expect(screen.getByRole("combobox")).toBe(select);
  expect(select.value).toBe("b");
  expect(screen.getAllByRole("option").map(option => option.textContent)).toEqual(["Reopened"]);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("status")).toBeNull();
  expect(browserPanel.mock.calls.filter(([, , command]) => command.operation === "list")).toHaveLength(3);
});


it("scopes late placement errors to the selected tab, without suppressing its own error", async () => {
  const a = pending<unknown>();
  const b = pending<unknown>();
  let placementsOfB = 0;
  const { browserPanel } = install(command => command.operation !== "show" ? undefined
    : command.tab === "a" ? a.promise : ++placementsOfB === 1 ? b.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  picker.focus();
  await act(async () => fireEvent.change(picker, { target: { value:"b" } }));
  await act(async () => a.reject(new Error("A placement arrived late")));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(picker.value).toBe("b");
  expect(document.activeElement).toBe(picker);
  await act(async () => b.reject(new Error("B placement failed")));
  expect(screen.getByRole("alert").textContent).toContain("B placement failed");
  expect(screen.getByRole("alert").textContent).not.toContain("A placement");
  await act(async () => resize());
  expect(screen.queryByRole("alert")).toBeNull();
  expect(browserPanel.mock.calls.filter(([, , command]) => command.operation === "show").map(([, , command]) =>
    command.operation === "show" ? command.tab : null)).toEqual(["a","b","b"]);
  expect(picker.value).toBe("b");
});

it("keeps the explicit B selection and focus through current, stale and recovered list reads", async () => {
  const stale = pending<PanelTab[]>();
  const latest = pending<PanelTab[]>();
  const recovery = pending<PanelTab[]>();
  let lists = 0;
  const { browserPanel, tabsChanged } = install(command => {
    if (command.operation !== "list") return;
    return [undefined, stale.promise, latest.promise, recovery.promise][lists++];
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  picker.focus();
  await act(async () => tabsChanged());
  await act(async () => fireEvent.change(picker, { target: { value:"b" } }));
  const atSelection = browserPanel.mock.calls.length;
  const expectB = () => {
    expect(screen.getByRole("combobox")).toBe(picker);
    expect(picker.value).toBe("b");
    expect(document.activeElement).toBe(picker);
  };
  expectB();
  await act(async () => tabsChanged());
  await act(async () => latest.reject(new Error("Reading the current tab list failed temporarily")));
  expectB();
  expect(screen.getByRole("alert").textContent).toContain("current tab list failed");
  await act(async () => stale.reject(new Error("Outdated list failure from before selection")));
  expectB();
  expect(screen.getByRole("alert").textContent).toContain("current tab list failed");
  expect(screen.getByRole("alert").textContent).not.toContain("Outdated");
  await act(async () => tabsChanged());
  const third = { ...first, id:"c", title:"Third" };
  await act(async () => recovery.resolve([third, { ...second,title:"Second after refresh" }, first]));
  expectB();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getAllByRole("option").map(o => (o as HTMLOptionElement).value)).toEqual(["c","b","a"]);
  expect(browserPanel.mock.calls.slice(atSelection).map(([, , command]) => command.operation)).toEqual(["list","list"]);
});


it("does not release stale Back or leave Forward disabled after the owned Back receipt settles before list refresh",async () => {
  const receipt = pending<PanelTab[]>(), listing = pending<PanelTab[]>();
  const afterBack = {...first,canGoBack:false,canGoForward:true};
  let reads = 0, backCalls = 0;
  const {browserPanel,tabsChanged} = install(command => {
    if (command.operation === "list") return ++reads === 1 ? Promise.resolve([first,second]) : listing.promise;
    if (command.operation === "back" && ++backCalls === 1) return receipt.promise;
  });
  const {I18nProvider}=await import("./i18n");
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const chooser=await screen.findByRole<HTMLSelectElement>("combobox");
  const back=screen.getByRole<HTMLButtonElement>("button",{name:"Back"});
  const forward=screen.getByRole<HTMLButtonElement>("button",{name:"Forward"});
  expect(back.disabled).toBe(false);
  expect(forward.disabled).toBe(true);
  await act(async () => { fireEvent.click(back); tabsChanged(); });
  chooser.focus();
  expect(back.getAttribute("aria-disabled")).toBe("true");
  expect(reads).toBe(2);
  await act(async () => { receipt.resolve([afterBack,second]); });
  expect(back.disabled).toBe(true);
  expect(forward.disabled).toBe(false);
  expect(forward.hasAttribute("aria-disabled")).toBe(false);
  expect(document.activeElement).toBe(chooser);
  fireEvent.click(back);
  expect(backCalls).toBe(1);
  await act(async () => { listing.resolve([afterBack,second]); });
  expect(back.disabled).toBe(true);
  expect(forward.disabled).toBe(false);
  expect(document.activeElement).toBe(chooser);
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation).filter(op => op !== "show" && op !== "hide"))
    .toEqual(["list","back","list"]);
});

it("does not regress fresh history controls when a pre-ACK listing arrives late, then follows a post-ACK listing",async () => {
  const receipt = pending<PanelTab[]>(), preAck = pending<PanelTab[]>(), postAck = pending<PanelTab[]>();
  const acknowledged = {...first,title:"Action summary title",canGoBack:false,canGoForward:true};
  const preAckTab = {...first,title:"Listing title from pre-ACK read"};
  const postAckTab = {...first,title:"Fresh authoritative title"};
  let reads = 0;
  const {browserPanel,tabsChanged} = install(command => {
    if (command.operation === "list") return ++reads === 1 ? Promise.resolve([first,second])
      : reads === 2 ? preAck.promise : postAck.promise;
    if (command.operation === "back") return receipt.promise;
  });
  const {I18nProvider}=await import("./i18n");
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const chooser=await screen.findByRole<HTMLSelectElement>("combobox");
  const back=screen.getByRole<HTMLButtonElement>("button",{name:"Back"});
  const forward=screen.getByRole<HTMLButtonElement>("button",{name:"Forward"});
  await act(async () => { fireEvent.click(back); tabsChanged(); });
  chooser.focus();
  await act(async () => { receipt.resolve([acknowledged,second]); });
  expect(back.disabled).toBe(true);
  expect(forward.disabled).toBe(false);

  await act(async () => { preAck.resolve([preAckTab,second]); });
  expect(screen.getByRole("option",{name:preAckTab.title})).toBeTruthy();
  expect(screen.queryByRole("option",{name:acknowledged.title})).toBeNull();
  expect(chooser.value).toBe("a");
  expect(back.disabled).toBe(true);
  expect(forward.disabled).toBe(false);
  expect(document.activeElement).toBe(chooser);
  fireEvent.click(back);

  await act(async () => { tabsChanged(); postAck.resolve([postAckTab,second]); });
  expect(screen.getByRole("option",{name:postAckTab.title})).toBeTruthy();
  expect(back.disabled).toBe(false);
  expect(forward.disabled).toBe(true);
  expect(document.activeElement).toBe(chooser);
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation).filter(op => op !== "show" && op !== "hide"))
    .toEqual(["list","back","list","list"]);
});

it("keeps the newer authoritative listing if a Back summary that disagrees arrives after it",async () => {
  const receipt = pending<PanelTab[]>(), listing = pending<PanelTab[]>();
  const newest = {...first,title:"Newest authoritative A",canGoBack:true,canGoForward:false};
  const olderReceipt = {...first,title:"Older summary A",canGoBack:false,canGoForward:true};
  let reads = 0;
  const {tabsChanged} = install(command => {
    if (command.operation === "list") return ++reads === 1 ? Promise.resolve([first,second]) : listing.promise;
    if (command.operation === "back") return receipt.promise;
  });
  const {I18nProvider}=await import("./i18n");
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const chooser=await screen.findByRole<HTMLSelectElement>("combobox");
  const back=screen.getByRole<HTMLButtonElement>("button",{name:"Back"});
  const forward=screen.getByRole<HTMLButtonElement>("button",{name:"Forward"});
  await act(async () => { fireEvent.click(back); tabsChanged(); listing.resolve([newest,second]); });
  chooser.focus();
  expect(screen.getByRole("option",{name:newest.title})).toBeTruthy();
  expect(back.getAttribute("aria-disabled")).toBe("true");
  await act(async () => { receipt.resolve([olderReceipt,second]); });
  expect(back.disabled).toBe(false);
  expect(back.hasAttribute("aria-disabled")).toBe(false);
  expect(forward.disabled).toBe(true);
  expect(screen.getByRole("option",{name:newest.title})).toBeTruthy();
  expect(screen.queryByRole("option",{name:olderReceipt.title})).toBeNull();
  expect(document.activeElement).toBe(chooser);
});

it("cannot apply a successful old conversation's Back receipt to a new owner with the same selected ID",async () => {
  const receipt = pending<PanelTab[]>();
  const otherSession = "another-owner", otherTab = {...first,title:"Other owner's A"};
  const {browserPanel} = install((command,owner) => {
    if (command.operation === "list") return Promise.resolve(owner === sessionId ? [first,second] : [otherTab]);
    if (command.operation === "back" && owner === sessionId) return receipt.promise;
  });
  const {I18nProvider}=await import("./i18n");
  const myPanel=(owner:string) => <I18nProvider language="en-US"><BrowserPanel root={root} sessionId={owner}/></I18nProvider>;
  const {rerender}=render(myPanel(sessionId));
  await screen.findByRole("option",{name:first.title});
  await act(async () => { fireEvent.click(screen.getByRole("button",{name:"Back"})); });
  rerender(myPanel(otherSession));
  const chooser=await screen.findByRole<HTMLSelectElement>("combobox");
  chooser.focus();
  const back=screen.getByRole<HTMLButtonElement>("button",{name:"Back"});
  const forward=screen.getByRole<HTMLButtonElement>("button",{name:"Forward"});
  await act(async () => { receipt.resolve([{...first,canGoBack:false,canGoForward:true}]); });
  expect(back.disabled).toBe(false);
  expect(back.hasAttribute("aria-disabled")).toBe(false);
  expect(forward.disabled).toBe(true);
  expect(screen.getByRole("option",{name:otherTab.title})).toBeTruthy();
  expect(document.activeElement).toBe(chooser);
  expect(browserPanel).not.toHaveBeenCalledWith(root,otherSession,{operation:"back",tab:"a"});
});

it("announces pending history on the newly selected tab and offers a manual retry after rejection", async () => {
  const pendingBack = pending<unknown>();
  let bBackCalls = 0;
  const { browserPanel } = install(command => {
    if (command.operation === "list") return Promise.resolve([first, {...second,canGoForward:true}]);
    if (command.operation === "back" && command.tab === "b" && ++bBackCalls === 1) return pendingBack.promise;
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole("combobox");
  await act(async () => fireEvent.change(picker,{target:{value:"b"}}));
  const back = screen.getByRole<HTMLButtonElement>("button",{name:"\u540e\u9000"});
  const forward = screen.getByRole<HTMLButtonElement>("button",{name:"\u524d\u8fdb"});
  back.focus();
  await act(async () => fireEvent.click(back));
  // The Electron list still says busy:false; only the local operation is in flight.
  expect(back.getAttribute("aria-disabled")).toBe("true");
  expect(forward.getAttribute("aria-disabled")).toBe("true");
  expect(back.disabled).toBe(false);
  expect(document.activeElement).toBe(back);
  await act(async () => { fireEvent.click(back); fireEvent.click(forward); });
  expect(bBackCalls).toBe(1);
  expect(browserPanel).not.toHaveBeenCalledWith(root,sessionId,{operation:"forward",tab:"b"});

  await act(async () => pendingBack.reject(new Error("Only B navigation failed")));
  expect(screen.getByRole("alert").textContent).toContain("Only B navigation failed");
  expect(document.activeElement).toBe(back);
  expect(back.hasAttribute("aria-disabled")).toBe(false);
  expect(forward.hasAttribute("aria-disabled")).toBe(false);
  expect(bBackCalls).toBe(1);
  await act(async () => fireEvent.click(back));
  expect(bBackCalls).toBe(2);
  expect(screen.queryByRole("alert")).toBeNull();
});

it("shows only each selected tab's local busy history and clears it on a late rejection", async () => {
  const pendingA = pending<unknown>();
  let aBackCalls = 0;
  const { browserPanel } = install(command => command.operation === "back" && command.tab === "a" && ++aBackCalls === 1
    ? pendingA.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole("combobox");
  const back = screen.getByRole("button",{name:"\u540e\u9000"});
  const select = (id: string) => act(async () => fireEvent.change(picker,{target:{value:id}}));
  await act(async () => fireEvent.click(back));
  await select("b");
  expect(back.hasAttribute("aria-disabled")).toBe(false);
  await act(async () => fireEvent.click(back));
  expect(browserPanel).toHaveBeenCalledWith(root,sessionId,{operation:"back",tab:"b"});

  await select("a");
  expect(back.getAttribute("aria-disabled")).toBe("true");
  await select("b");
  await act(async () => pendingA.reject(new Error("A rejected after switching away")));
  expect(screen.queryByRole("alert")).toBeNull();
  await select("a");
  expect(back.hasAttribute("aria-disabled")).toBe(false);
  expect(aBackCalls).toBe(1);
  await act(async () => fireEvent.click(back));
  expect(aBackCalls).toBe(2);
});


it("keeps Reload focused but unavailable during the same tab's request and releases it after rejection", async () => {
  const request = pending<unknown>();
  let tabs: PanelTab[] = [first, second];
  const { browserPanel, tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs)
    : command.operation === "reload" ? request.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole("combobox");
  await act(async () => fireEvent.change(picker,{target:{value:"b"}}));
  const reload = screen.getByRole<HTMLButtonElement>("button",{name:"\u91cd\u65b0\u52a0\u8f7d"});
  const calls = () => browserPanel.mock.calls.filter(([, , command]) => command.operation === "reload");
  const unavailable = () => {
    expect(reload.getAttribute("aria-disabled")).toBe("true");
    expect(reload.disabled).toBe(false);
    expect(reload.style.opacity).toBe("0.45");
    expect(document.activeElement).toBe(reload);
  };
  reload.focus();
  await act(async () => fireEvent.click(reload));
  unavailable();
  await act(async () => fireEvent.click(reload));
  expect(calls()).toHaveLength(1);
  await act(async () => { tabs = [first, {...second,busy:true}]; tabsChanged(); });
  unavailable();
  await act(async () => fireEvent.click(reload));
  expect(calls()).toEqual([[root,sessionId,{operation:"reload",tab:"b"}]]);
  await act(async () => request.reject(new Error("B reload failed")));
  expect(screen.getByRole("alert").textContent).toContain("B reload failed");
  unavailable();
  await act(async () => { tabs = [first,second]; tabsChanged(); });
  expect(reload.hasAttribute("aria-disabled")).toBe(false);
  expect(reload.style.opacity).toBe("");
  expect(document.activeElement).toBe(reload);
  expect(calls()).toHaveLength(1);
});


it.each([
  ["zh-CN", "\u91cd\u65b0\u52a0\u8f7d", "\u91cd\u65b0\u52a0\u8f7d \u00B7 \u6267\u884c\u5931\u8d25", "Error: Fixture <details> did not load"],
  ["en-US", "Reload", "Reload \u00B7 Execution failed", ""],
] as const)("names the failed selected-tab Reload in %s even without an error detail", async (language,label,prefix,detail) => {
  const { I18nProvider } = await import("./i18n");
  const { browserPanel } = install(command =>
    command.operation === "reload" ? Promise.reject(detail) : undefined);
  render(<I18nProvider language={language}><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const picker = await screen.findByRole("combobox");
  await act(async () => { fireEvent.change(picker,{target:{value:"b"}}); });
  await act(async () => { fireEvent.click(screen.getByRole("button",{name:label})); });
  const alert = screen.getByRole("alert");
  expect(alert.textContent).toBe(detail ? prefix + ": " + detail : prefix);
  expect(alert.querySelector("details")).toBeNull();
  expect(browserPanel.mock.calls.filter(([, , command]) => command.operation === "reload"))
    .toEqual([[root,sessionId,{operation:"reload",tab:"b"}]]);
  await act(async () => { fireEvent.change(picker,{target:{value:"a"}}); });
  expect(screen.queryByRole("alert")).toBeNull();
});


it("reports A's Reload failure when A is active again before it finishes", async () => {
  const aRequest = pending<unknown>();
  let aReloads = 0;
  const { browserPanel } = install(command =>
    command.operation === "reload" && command.tab === "a" && ++aReloads === 1 ? aRequest.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  const reload = screen.getByRole<HTMLButtonElement>("button",{name:"\u91cd\u65b0\u52a0\u8f7d"});
  const select = (value: string) => act(async () => fireEvent.change(picker,{target:{value}}));
  const sent = () => browserPanel.mock.calls.map(([, , command]) => command).filter(command => command.operation === "reload");
  await act(async () => fireEvent.click(reload));
  await select("b");
  expect(reload.hasAttribute("aria-disabled")).toBe(false);
  await act(async () => fireEvent.click(reload));
  expect(screen.queryByRole("alert")).toBeNull();

  await select("a");
  expect(picker.value).toBe("a");
  expect(reload.getAttribute("aria-disabled")).toBe("true");
  await act(async () => fireEvent.click(reload));
  expect(sent()).toEqual([{operation:"reload",tab:"a"},{operation:"reload",tab:"b"}]);
  await act(async () => aRequest.reject(new Error("Only A could not load")));
  expect(screen.getByRole("alert").textContent).toContain("Only A could not load");
  expect(reload.hasAttribute("aria-disabled")).toBe(false);
  // The failure waits for a new deliberate click. It is neither retried nor sent to B.
  expect(sent()).toEqual([{operation:"reload",tab:"a"},{operation:"reload",tab:"b"}]);
  await act(async () => fireEvent.click(reload));
  expect(sent()).toEqual([{operation:"reload",tab:"a"},{operation:"reload",tab:"b"},{operation:"reload",tab:"a"}]);
  expect(screen.queryByRole("alert")).toBeNull();
});

it("does not let an older rejection on the selected tab overwrite a newer Close error", async () => {
  const reloadRequest = pending<unknown>();
  const { browserPanel } = install(command =>
    command.operation === "reload" ? reloadRequest.promise :
      command.operation === "close" ? Promise.reject(new Error("Close was not accepted")) : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const reload = await screen.findByRole("button",{name:"\u91cd\u65b0\u52a0\u8f7d"});
  const close = screen.getByRole("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  await act(async () => fireEvent.click(reload));
  await act(async () => fireEvent.click(close));
  expect(screen.getByRole("alert").textContent).toContain("Close was not accepted");
  await act(async () => reloadRequest.reject(new Error("Older Reload failure")));
  expect(screen.getByRole("alert").textContent).toContain("Close was not accepted");
  expect(screen.getByRole("alert").textContent).not.toContain("Older Reload failure");
  expect(browserPanel.mock.calls.map(([, , command]) => command).filter(command =>
    command.operation === "reload" || command.operation === "close"))
    .toEqual([{operation:"reload",tab:"a"},{operation:"close",tab:"a"}]);
});


it("moves focus from Close to the sibling tab chooser after the selected tab is gone", async () => {
  const request = pending<unknown>();
  let tabs: PanelTab[] = [first,second];
  const { browserPanel,tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs)
    : command.operation === "close" ? request.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  const close = screen.getByRole("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  expect(picker.value).toBe("a");
  close.focus();
  await act(async () => fireEvent.click(close));
  expect(document.activeElement).toBe(close);
  await act(async () => { request.resolve([]); });
  expect(picker.value).toBe("a");
  expect(document.activeElement).toBe(close);
  await act(async () => { tabs = [second]; tabsChanged(); });
  expect(picker.value).toBe("b");
  expect(document.activeElement).toBe(picker);
  expect(browserPanel.mock.calls.map(([, , command]) => command).filter(command => command.operation === "close"))
    .toEqual([{operation:"close",tab:"a"}]);
});

it("focuses the empty state after the user closes the final tab", async () => {
  const request = pending<unknown>();
  let tabs: PanelTab[] = [first];
  const { tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs)
    : command.operation === "close" ? request.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const close = await screen.findByRole("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  close.focus();
  await act(async () => fireEvent.click(close));
  // The authoritative list can remove the tab before the Close IPC promise finishes.
  await act(async () => { tabs = []; tabsChanged(); });
  const empty = screen.getByRole("status");
  expect(empty.textContent).toBe("\u6b64\u4f1a\u8bdd\u5c1a\u65e0\u6d4f\u89c8\u5668\u6807\u7b7e\u9875\u3002");
  expect(document.activeElement).toBe(empty);
  expect(empty.tabIndex).toBe(-1);
  await act(async () => { request.resolve([]); });
  expect(document.activeElement).toBe(empty);
});

it("does not steal focus moved out of the panel while Close is pending", async () => {
  const request = pending<unknown>();
  let tabs: PanelTab[] = [first,second];
  const { tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs)
    : command.operation === "close" ? request.promise : undefined);
  render(<><BrowserPanel root={root} sessionId={sessionId}/><button type="button">Outside action</button></>);
  const close = await screen.findByRole("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  const outside = screen.getByRole("button",{name:"Outside action"});
  close.focus();
  await act(async () => fireEvent.click(close));
  outside.focus();
  await act(async () => { tabs = [second]; tabsChanged(); request.resolve([]); });
  expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("b");
  expect(document.activeElement).toBe(outside);
});


it("ignores a repeated Close activation until the authoritative list removes that tab", async () => {
  const firstRequest = pending<unknown>();
  let aAttempts = 0;
  let tabs: PanelTab[] = [first,second];
  const { browserPanel,tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs)
    : command.operation === "close" && command.tab === "a" ? ++aAttempts === 1
      ? firstRequest.promise : Promise.reject(new Error("The repeated Close was rejected")) : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  const close = screen.getByRole<HTMLButtonElement>("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  const sent = () => browserPanel.mock.calls.map(([, , command]) => command).filter(command => command.operation === "close");
  close.focus();
  await act(async () => { fireEvent.click(close); fireEvent.click(close); });
  // In the old implementation a second invocation rejected before the tab list was published,
  // replacing then clearing the first Close's focus marker.
  expect(screen.queryByRole("alert")).toBeNull();
  expect(close.getAttribute("aria-disabled")).toBe("true");
  expect(close.disabled).toBe(false);
  expect(document.activeElement).toBe(close);
  await act(async () => { firstRequest.resolve([]); });
  await act(async () => { tabsChanged(); });
  expect(close.getAttribute("aria-disabled")).toBe("true");
  await act(async () => { fireEvent.click(close); });
  expect(sent()).toEqual([{operation:"close",tab:"a"}]);

  await act(async () => { tabs = [second]; tabsChanged(); });
  expect(picker.value).toBe("b");
  expect(document.activeElement).toBe(picker);
  expect(close.hasAttribute("aria-disabled")).toBe(false);
  expect(fireEvent.keyDown(close,{key:"Enter",repeat:true})).toBe(false);
  expect(fireEvent.keyDown(close,{key:" ",repeat:true})).toBe(false);
  expect(fireEvent.keyDown(close,{key:"Enter",repeat:false})).toBe(true);
  expect(sent()).toEqual([{operation:"close",tab:"a"}]);
});

it("lets an actual Close rejection retain focus and release a deliberate retry", async () => {
  const rejected = pending<unknown>(), retry = pending<unknown>();
  let aAttempts = 0;
  let tabs: PanelTab[] = [first,second];
  const { browserPanel,tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs)
    : command.operation === "close" && command.tab === "a" ? ++aAttempts === 1 ? rejected.promise : retry.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  const close = screen.getByRole<HTMLButtonElement>("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  const sent = () => browserPanel.mock.calls.map(([, , command]) => command).filter(command => command.operation === "close");
  close.focus();
  await act(async () => { fireEvent.click(close); });
  expect(close.getAttribute("aria-disabled")).toBe("true");
  await act(async () => { rejected.reject(new Error("Close was not accepted")); });
  expect(screen.getByRole("alert").textContent).toContain("Close was not accepted");
  expect(close.hasAttribute("aria-disabled")).toBe(false);
  expect(document.activeElement).toBe(close);
  expect(sent()).toEqual([{operation:"close",tab:"a"}]);

  await act(async () => { fireEvent.click(close); });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(close.getAttribute("aria-disabled")).toBe("true");
  await act(async () => { tabs = [second]; tabsChanged(); });
  expect(document.activeElement).toBe(picker);
  await act(async () => { retry.resolve([]); });
  expect(sent()).toEqual([{operation:"close",tab:"a"},{operation:"close",tab:"a"}]);
});

it("honors an explicit selection during Close even when the updated list commits in the same batch", async () => {
  const request = pending<unknown>(), list = pending<PanelTab[]>();
  let read = 0;
  const { browserPanel,tabsChanged } = install(command => command.operation === "list" ? ++read === 1
    ? Promise.resolve([first,second]) : list.promise : command.operation === "close" ? request.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  const close = screen.getByRole<HTMLButtonElement>("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  close.focus();
  await act(async () => { fireEvent.click(close); tabsChanged(); });
  await act(async () => {
    fireEvent.change(picker,{target:{value:"b"}});
    close.focus();
    list.resolve([second]);
    request.resolve([]);
  });
  expect(picker.value).toBe("b");
  expect(close.hasAttribute("aria-disabled")).toBe(false);
  expect(document.activeElement).toBe(close);
  expect(browserPanel.mock.calls.map(([, , command]) => command).filter(command => command.operation === "close"))
    .toEqual([{operation:"close",tab:"a"}]);
});

it("keeps two intentionally selected tabs' Close attempts independent", async () => {
  const a = pending<unknown>(), b = pending<unknown>();
  let tabs: PanelTab[] = [first,second];
  const { browserPanel,tabsChanged } = install(command => command.operation === "list" ? Promise.resolve(tabs)
    : command.operation === "close" ? (command.tab === "a" ? a.promise : b.promise) : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker = await screen.findByRole<HTMLSelectElement>("combobox");
  const close = screen.getByRole<HTMLButtonElement>("button",{name:"\u5173\u95ed\u6807\u7b7e\u9875"});
  await act(async () => { fireEvent.click(close); });
  expect(close.getAttribute("aria-disabled")).toBe("true");
  await act(async () => { fireEvent.change(picker,{target:{value:"b"}}); });
  expect(close.hasAttribute("aria-disabled")).toBe(false);
  close.focus();
  await act(async () => { fireEvent.click(close); });
  expect(close.getAttribute("aria-disabled")).toBe("true");
  await act(async () => { a.reject(new Error("Only A did not close")); });
  expect(document.activeElement).toBe(close);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(close.getAttribute("aria-disabled")).toBe("true");
  await act(async () => { tabs = [first]; tabsChanged(); });
  expect(picker.value).toBe("a");
  expect(document.activeElement).toBe(picker);
  expect(close.hasAttribute("aria-disabled")).toBe(false);
  await act(async () => { b.resolve([]); });
  expect(browserPanel.mock.calls.map(([, , command]) => command).filter(command => command.operation === "close"))
    .toEqual([{operation:"close",tab:"a"},{operation:"close",tab:"b"}]);
});


it("can explicitly retry the first tab list after reopening the same session", async () => {
  const reopened = pending<PanelTab[]>(), retry = pending<PanelTab[]>();
  let reads = 0;
  const { browserPanel } = install(command => command.operation === "list"
    ? [Promise.resolve([first]), reopened.promise, retry.promise][reads++] : undefined);
  const panel = <BrowserPanel root={root} sessionId={sessionId}/>;
  const view = render(<>{panel}</>);
  await screen.findByText("First");
  view.rerender(<>{null}</>);
  const beforeReopen = browserPanel.mock.calls.length;
  view.rerender(<>{panel}</>);
  expect(screen.queryByRole("combobox")).toBeNull();
  await act(async () => { reopened.reject(new Error("could not read the reopened tab list")); });
  expect(screen.getByRole("alert").textContent).toContain("could not read the reopened tab list");
  const control = screen.getByRole<HTMLButtonElement>("button",{name:"\u91cd\u8bd5 \u00b7 \u6d4f\u89c8\u5668\u6807\u7b7e\u9875"});
  expect(reads).toBe(2);
  expect(control.hasAttribute("aria-disabled")).toBe(false);
  control.focus();
  await act(async () => { fireEvent.click(control); fireEvent.click(control); });
  expect(screen.getByRole("status").textContent).toBe("\u6b63\u5728\u52a0\u8f7d\u2026");
  expect(control.getAttribute("aria-disabled")).toBe("true");
  expect(control.disabled).toBe(false);
  expect(document.activeElement).toBe(control);
  expect(browserPanel.mock.calls.slice(beforeReopen)).toEqual([
    [root,sessionId,{operation:"list"}], [root,sessionId,{operation:"list"}],
  ]);

  await act(async () => { retry.resolve([second]); });
  const selector = screen.getByRole<HTMLSelectElement>("combobox");
  expect(selector.value).toBe("b");
  expect(document.activeElement).toBe(selector);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(control.isConnected).toBe(false);
  expect(browserPanel.mock.calls.slice(beforeReopen)).toEqual([
    [root,sessionId,{operation:"list"}], [root,sessionId,{operation:"list"}],
    [root,sessionId,{operation:"show",tab:"b",bounds:{x:0,y:0,width:100,height:100}}],
  ]);
});

it("retains Retry focus when another list read fails and transfers it to the confirmed empty state", async () => {
  const firstRetry = pending<PanelTab[]>();
  let reads = 0;
  const { I18nProvider } = await import("./i18n");
  const { browserPanel } = install(command => command.operation !== "list" ? undefined :
    ++reads === 1 ? Promise.reject(new Error("initial list failed")) : reads === 2 ? firstRetry.promise : Promise.resolve([]));
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  expect((await screen.findByRole("alert")).textContent).toContain("initial list failed");
  const label = {name:"Retry \u00b7 Browser tab"};
  const control = screen.getByRole<HTMLButtonElement>("button",label);
  control.focus();
  await act(async () => { fireEvent.click(control); });
  await act(async () => { firstRetry.reject(new Error("retry failed too")); });
  expect(screen.getByRole("button",label)).toBe(control);
  expect(document.activeElement).toBe(control);
  expect(control.hasAttribute("aria-disabled")).toBe(false);
  expect(screen.getByRole("alert").textContent).toContain("retry failed too");
  expect(reads).toBe(2);
  await act(async () => { fireEvent.click(control); });
  const empty = screen.getByRole("status");
  expect(empty.textContent).toBe("This conversation has no browser tabs yet.");
  expect(document.activeElement).toBe(empty);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(["list","list","list"]);
});

it("lets a newer list update win without taking focus back after the user left Retry", async () => {
  const manual = pending<PanelTab[]>(), newer = pending<PanelTab[]>();
  let reads = 0;
  const { browserPanel,tabsChanged } = install(command => command.operation !== "list" ? undefined :
    ++reads === 1 ? Promise.reject(new Error("transient list error")) : reads === 2 ? manual.promise : newer.promise);
  render(<><BrowserPanel root={root} sessionId={sessionId}/><button type="button">Outside action</button></>);
  await screen.findByRole("alert");
  const retry = screen.getByRole<HTMLButtonElement>("button",{name:"\u91cd\u8bd5 \u00b7 \u6d4f\u89c8\u5668\u6807\u7b7e\u9875"});
  const outside = screen.getByRole("button",{name:"Outside action"});
  retry.focus();
  await act(async () => { fireEvent.click(retry); tabsChanged(); });
  outside.focus();
  await act(async () => { manual.reject(new Error("old list failure")); });
  expect(retry.getAttribute("aria-disabled")).toBe("true");
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async () => { newer.resolve([second]); });
  expect(document.activeElement).toBe(outside);
  expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("b");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(["list","list","list","show"]);
});


it("does not mistake a blank list failure for empty or let its old Retry alter a reopened panel", async () => {
  const oldRetry = pending<PanelTab[]>(), reopened = pending<PanelTab[]>();
  let reads = 0;
  const { browserPanel } = install(command => command.operation === "list"
    ? ++reads === 1 ? Promise.reject("") : reads === 2 ? oldRetry.promise : reopened.promise : undefined);
  const panel = (open: boolean) => <>{open && <BrowserPanel root={root} sessionId={sessionId}/>}
    <button type="button">Outside action</button></>;
  const view = render(panel(true));
  expect((await screen.findByRole("alert")).textContent).toBe("\u6267\u884c\u5931\u8d25");
  expect(screen.queryByRole("status")).toBeNull();
  const retry = screen.getByRole("button",{name:"\u91cd\u8bd5 \u00b7 \u6d4f\u89c8\u5668\u6807\u7b7e\u9875"});
  retry.focus();
  await act(async () => { fireEvent.click(retry); });
  view.rerender(panel(false));
  const outside = screen.getByRole("button",{name:"Outside action"});
  outside.focus();
  view.rerender(panel(true));
  await act(async () => { oldRetry.resolve([first]); });
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(outside);
  await act(async () => { reopened.resolve([second]); });
  expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("b");
  expect(document.activeElement).toBe(outside);
  expect(browserPanel.mock.calls.map(([, , c]) => c.operation)).toEqual(["list","list","list","show"]);
});


it("keeps focus in the browser tab list when a background update removes the final tab",async () => {
  const remove = pending<PanelTab[]>();
  let reads = 0;
  const { browserPanel,tabsChanged } = install(command => command.operation === "list"
    ? ++reads === 1 ? Promise.resolve([first]) : remove.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const oldPicker = await screen.findByRole<HTMLSelectElement>("combobox");
  oldPicker.focus();
  await act(async () => { tabsChanged(); });
  expect(document.activeElement).toBe(oldPicker);
  expect(screen.queryByRole("status")).toBeNull();

  // A run can release its last ephemeral tab without any user Close action.
  await act(async () => { remove.resolve([]); });
  const empty = screen.getByRole("status");
  expect(oldPicker.isConnected).toBe(false);
  expect(empty.textContent).toBe("\u6b64\u4f1a\u8bdd\u5c1a\u65e0\u6d4f\u89c8\u5668\u6807\u7b7e\u9875\u3002");
  expect(document.activeElement).toBe(empty);
  expect(browserPanel.mock.calls.map(([, , c]) => c.operation).filter(op => op !== "show" && op !== "hide"))
    .toEqual(["list","list"]);
});

it.each([
  ["moves focus from a removed Reload to the confirmed empty status", false],
  ["leaves outside focus alone when Reload is removed", true],
] as const)("%s", async (_description, leaveToolbar) => {
  const remove = pending<PanelTab[]>();
  let reads = 0;
  const { browserPanel, tabsChanged } = install(command => command.operation === "list"
    ? ++reads === 1 ? Promise.resolve([first]) : remove.promise : undefined);
  render(<><BrowserPanel root={root} sessionId={sessionId}/><button type="button">Outside action</button></>);
  const reload = await screen.findByRole<HTMLButtonElement>("button", {name: "\u91cd\u65b0\u52a0\u8f7d"});
  const outside = screen.getByRole("button", {name: "Outside action"});
  reload.focus();
  await act(async () => { tabsChanged(); });
  expect(document.activeElement).toBe(reload);
  expect(screen.queryByRole("status")).toBeNull();
  if (leaveToolbar) outside.focus();

  await act(async () => { remove.resolve([]); });
  const empty = screen.getByRole("status");
  expect(empty.textContent).toBe("\u6b64\u4f1a\u8bdd\u5c1a\u65e0\u6d4f\u89c8\u5668\u6807\u7b7e\u9875\u3002");
  expect(reload.isConnected).toBe(false);
  expect(document.activeElement).toBe(leaveToolbar ? outside : empty);
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation).filter(op => op !== "show" && op !== "hide"))
    .toEqual(["list", "list"]);
});

it("does not move focus into loading when a newer read starts before committing a last-tab removal", async () => {
  const removed = pending<PanelTab[]>(), newest = pending<PanelTab[]>();
  let reads = 0;
  const { browserPanel, tabsChanged } = install(command => {
    if (command.operation !== "list") return undefined;
    return ++reads === 1 ? Promise.resolve([first]) : reads === 2 ? removed.promise : newest.promise;
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const reload = await screen.findByRole<HTMLButtonElement>("button", {name: "\u91cd\u65b0\u52a0\u8f7d"});
  reload.focus();
  await act(async () => { tabsChanged(); });

  await act(async () => {
    removed.resolve([]);
    // The fake returns this same Promise: the component awaits it before this test does.
    await removed.promise;
    await Promise.resolve();
    expect(reload.isConnected).toBe(true);
    expect(document.activeElement).toBe(reload);
    tabsChanged();
  });
  expect(reads).toBe(3);
  const loading = screen.getByRole("status");
  expect(loading.textContent).toBe("\u6b63\u5728\u52a0\u8f7d\u2026");
  expect(reload.isConnected).toBe(false);
  expect(document.activeElement).not.toBe(loading);

  await act(async () => { newest.resolve([second]); });
  const picker = screen.getByRole<HTMLSelectElement>("combobox");
  expect(picker.value).toBe(second.id);
  expect(document.activeElement).not.toBe(picker);
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation).filter(op => op !== "show" && op !== "hide"))
    .toEqual(["list", "list", "list"]);
});

it("moves focus from the empty tab state to the chooser when a background update adds a tab",async () => {
  const added = pending<PanelTab[]>();
  let reads = 0;
  const { browserPanel,tabsChanged } = install(command => command.operation === "list"
    ? ++reads === 1 ? Promise.resolve([]) : added.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  await screen.findByText("\u6b64\u4f1a\u8bdd\u5c1a\u65e0\u6d4f\u89c8\u5668\u6807\u7b7e\u9875\u3002");
  const empty = screen.getByRole("status");
  empty.focus();
  await act(async () => { tabsChanged(); });
  expect(document.activeElement).toBe(empty);
  await act(async () => { added.resolve([second]); });
  const picker = screen.getByRole<HTMLSelectElement>("combobox");
  expect(picker.value).toBe("b");
  expect(document.activeElement).toBe(picker);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(browserPanel.mock.calls.map(([, , c]) => c.operation).filter(op => op !== "show" && op !== "hide"))
    .toEqual(["list","list"]);
});

it("does not move focus from outside the browser tab list on empty and nonempty background updates",async () => {
  const remove = pending<PanelTab[]>(), add = pending<PanelTab[]>();
  let reads = 0;
  const { tabsChanged } = install(command => command.operation === "list"
    ? ++reads === 1 ? Promise.resolve([first]) : reads === 2 ? remove.promise : add.promise : undefined);
  render(<><BrowserPanel root={root} sessionId={sessionId}/><button type="button">Outside action</button></>);
  const picker = await screen.findByRole("combobox");
  const outside = screen.getByRole("button",{name:"Outside action"});
  picker.focus();
  await act(async () => { tabsChanged(); });
  outside.focus();
  await act(async () => { remove.resolve([]); });
  expect(screen.getByRole("status").textContent).toContain("\u5c1a\u65e0");
  expect(document.activeElement).toBe(outside);
  await act(async () => { tabsChanged(); add.resolve([second]); });
  expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("b");
  expect(document.activeElement).toBe(outside);
});


it.each(["action","list"] as const)("keeps independent action and list errors on the stale owned list when %s fails first",async firstFailure => {
  const listing = pending<PanelTab[]>(), reloadResult = pending<unknown>(), retryListing = pending<PanelTab[]>();
  const tabs = [first,second];
  let listReads = 0;
  const { browserPanel,tabsChanged } = install(command => {
    if (command.operation === "list") return ++listReads === 1 ? Promise.resolve(tabs) : listReads === 2 ? listing.promise : retryListing.promise;
    if (command.operation === "reload") return reloadResult.promise;
  });
  const { I18nProvider } = await import("./i18n");
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const chooser = await screen.findByRole<HTMLSelectElement>("combobox");
  fireEvent.change(chooser,{target:{value:"b"}});
  fireEvent.click(screen.getByRole("button",{name:"Reload"}));
  chooser.focus();
  await act(async () => { tabsChanged(); });
  const listDetail = "Synthetic current list read failed.";
  const actionDetail = "Synthetic selected reload failed.";
  const failList = () => act(async () => { listing.reject(new Error(listDetail)); });
  const failAction = () => act(async () => { reloadResult.reject(new Error(actionDetail)); });
  if (firstFailure === "list") {
    await failList();
    await failAction();
  } else {
    await failAction();
    await failList();
  }
  const text = () => screen.getByRole("alert").textContent;
  const staleText = "Showing the last confirmed tab list.";
  expect(text()).toContain(listDetail);
  expect(text()).toContain(actionDetail);
  expect(screen.getByText(staleText).id).toBe(chooser.getAttribute("aria-describedby"));
  expect(chooser.value).toBe("b");
  expect(chooser.options).toHaveLength(2);
  expect(document.activeElement).toBe(chooser);
  expect(listReads).toBe(2);
  const retry = screen.getByRole("button",{name:"Retry \u00b7 Browser tab"});
  await act(async () => { fireEvent.click(retry); });
  expect(screen.getByText(staleText)).toBeTruthy();
  expect(retry.getAttribute("aria-disabled")).toBe("true");
  expect(chooser.value).toBe("b");
  await act(async () => { retryListing.resolve(tabs); });
  expect(screen.queryByText(staleText)).toBeNull();
  expect(chooser.hasAttribute("aria-describedby")).toBe(false);
  expect(text()).toContain(actionDetail);
  expect(text()).not.toContain(listDetail);
  expect(chooser.value).toBe("b");
  expect(document.activeElement).toBe(chooser);
  expect(browserPanel.mock.calls.map(([, , command]) => command.operation).filter(operation => operation !== "show" && operation !== "hide"))
    .toEqual(["list","reload","list","list"]);
});

it.each([false,true])("labels a failed list as last confirmed only after a genuine snapshot (confirmed empty: %s)", async confirmedEmpty => {
  const listing = pending<PanelTab[]>();
  let reads = 0;
  const { tabsChanged } = install(command => {
    if (command.operation === "list") return ++reads === 1 && confirmedEmpty ? Promise.resolve([]) : listing.promise;
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  if (confirmedEmpty) {
    await screen.findByText("\u6b64\u4f1a\u8bdd\u5c1a\u65e0\u6d4f\u89c8\u5668\u6807\u7b7e\u9875\u3002");
    await act(async () => { tabsChanged(); });
  }
  await act(async () => { listing.reject(new Error("Synthetic tab listing failed.")); });
  expect(screen.getByRole("alert").textContent).toContain("Synthetic tab listing failed.");
  const stale = confirmedEmpty
    ? screen.queryByText("\u4e0a\u6b21\u786e\u8ba4\u7684\u6807\u7b7e\u5217\u8868\u4e3a\u7a7a\u3002\u5f53\u524d\u5217\u8868\u5c1a\u672a\u786e\u8ba4\u3002")
    : screen.queryByText("\u663e\u793a\u4e0a\u6b21\u6210\u529f\u8bfb\u53d6\u7684\u6807\u7b7e\u5217\u8868\u3002");
  expect(Boolean(stale)).toBe(confirmedEmpty);
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(reads).toBe(confirmedEmpty ? 2 : 1);
});

it.each(["list","placement"] as const)("keeps the independent tab list and selected placement errors visible until %s recovers",async recovery => {
  const listing = pending<PanelTab[]>(), placement = pending<unknown>();
  const tabs = [first,{...second,busy:true}];
  let listReads = 0, placementsOfB = 0;
  const {browserPanel,tabsChanged} = install(command => {
    if (command.operation === "list") return ++listReads === 2 ? listing.promise : Promise.resolve(tabs);
    if (command.operation === "show" && command.tab === "b" && ++placementsOfB === 1) return placement.promise;
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const chooser = await screen.findByRole<HTMLSelectElement>("combobox");
  chooser.focus();
  await act(async () => { fireEvent.change(chooser,{target:{value:"b"}}); tabsChanged(); });
  const listDetail = "Could not read the browser tab list.";
  const visibleDetail = "Browser panel is outside the window.";
  const text = () => screen.getByRole("alert").textContent;
  const failList = () => act(async () => { listing.reject(new Error(listDetail)); });
  const failPlacement = () => act(async () => { placement.reject(new Error(visibleDetail)); });
  if (recovery === "list") {
    await failPlacement();
    expect(text()).toContain(visibleDetail);
    await failList();
  } else {
    await failList();
    expect(text()).toContain(listDetail);
    await failPlacement();
  }
  // The broken read still has its own retry. It must not conceal why the visible page failed.
  expect(text()).toContain(listDetail);
  expect(text()).toContain(visibleDetail);
  expect(chooser.value).toBe("b");
  expect(document.activeElement).toBe(chooser);
  const retry = screen.getByRole("button",{name:"\u91cd\u8bd5 \u00b7 \u6d4f\u89c8\u5668\u6807\u7b7e\u9875"});
  if (recovery === "list") {
    await act(async () => { fireEvent.click(retry); });
    expect(text()).toContain(visibleDetail);
    expect(text()).not.toContain(listDetail);
    expect(placementsOfB).toBe(1);
    await act(async () => { resize(); });
  } else {
    await act(async () => { resize(); });
    expect(text()).toContain(listDetail);
    expect(text()).not.toContain(visibleDetail);
    expect(listReads).toBe(2);
    await act(async () => { fireEvent.click(retry); });
  }
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(chooser);
  expect(chooser.value).toBe("b");
  expect(listReads).toBe(3);
  expect(placementsOfB).toBe(2);
  expect(browserPanel.mock.calls.map(([, , c])=>c.operation).every(op=>op==="list" || op==="show" || op==="hide")).toBe(true);
});


it.each(["succeeds","fails"] as const)("retains A's completed reload error across a tab switch while B %s",async outcome => {
  const firstA = pending<unknown>();
  let attemptsA = 0;
  const {browserPanel} = install(command => {
    if (command.operation !== "reload") return;
    if (command.tab === "a") return ++attemptsA === 1 ? firstA.promise : undefined;
    if (outcome === "fails") return Promise.reject(new Error("Only B's reload failed"));
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const chooser = await screen.findByRole<HTMLSelectElement>("combobox");
  const reload = screen.getByRole("button",{name:"\u91cd\u65b0\u52a0\u8f7d"});
  const select = (value: string) => act(async () => { fireEvent.change(chooser,{target:{value}}); });
  const invoke = () => act(async () => { fireEvent.click(reload); });
  const actions = () => browserPanel.mock.calls.map(([, , command])=>command).filter(command=>command.operation==="reload");
  expect(chooser.value).toBe("a");
  await invoke();
  await act(async () => { firstA.reject(new Error("Only A's reload failed")); });
  expect(screen.getByRole("alert").textContent).toContain("Only A's reload failed");

  await select("b");
  expect(screen.queryByRole("alert")).toBeNull();
  await invoke();
  if (outcome === "fails") expect(screen.getByRole("alert").textContent).toContain("Only B's reload failed");
  else expect(screen.queryByRole("alert")).toBeNull();

  await select("a");
  expect(screen.getByRole("alert").textContent).toContain("Only A's reload failed");
  expect(screen.getByRole("alert").textContent).not.toContain("Only B's reload failed");
  expect(actions()).toEqual([{operation:"reload",tab:"a"},{operation:"reload",tab:"b"}]);
  await invoke();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(actions()).toEqual([{operation:"reload",tab:"a"},{operation:"reload",tab:"b"},{operation:"reload",tab:"a"}]);

  await select("b");
  if (outcome === "fails") expect(screen.getByRole("alert").textContent).toContain("Only B's reload failed");
  else expect(screen.queryByRole("alert")).toBeNull();
  expect(actions()).toHaveLength(3);
});


it.each(["already reported","still pending"] as const)("never attaches an operation failure from a removed tab ID to its replacement: %s",async beforeRemoval => {
  let items = [first,second];
  const old = pending<unknown>();
  const {browserPanel,tabsChanged} = install(command => command.operation === "list" ? Promise.resolve(items)
    : command.operation === "reload" && command.tab === "a" ? old.promise : undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const chooser = await screen.findByRole<HTMLSelectElement>("combobox");
  const reload = screen.getByRole("button",{name:"\u91cd\u65b0\u52a0\u8f7d"});
  await act(async () => { fireEvent.click(reload); });
  const reject = () => act(async () => { old.reject(new Error("The removed tab failed")); });
  if (beforeRemoval === "already reported") {
    await reject();
    expect(screen.getByRole("alert").textContent).toContain("The removed tab failed");
  }
  await act(async () => { items = [second]; tabsChanged(); });
  expect(chooser.value).toBe("b");
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async () => { items = [second,{...first,title:"Replacement A"}]; tabsChanged(); });
  await act(async () => { fireEvent.change(chooser,{target:{value:"a"}}); });
  expect(chooser.value).toBe("a");
  expect(screen.getByRole("option",{name:"Replacement A"})).toBeTruthy();
  if (beforeRemoval === "still pending") await reject();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(browserPanel.mock.calls.map(([, , command])=>command).filter(command=>command.operation==="reload"))
    .toEqual([{operation:"reload",tab:"a"}]);
});


it("focuses the existing Retry control when an already focused empty tab list fails on a later refresh after reopening",async () => {
  const late = pending<PanelTab[]>();
  let reads = 0;
  const {browserPanel,tabsChanged} = install(command => {
    if (command.operation !== "list") return;
    switch (++reads) {
      case 1: return Promise.resolve([first]);
      case 2: return Promise.reject(new Error("The reopened list was temporarily unavailable"));
      case 3: return Promise.resolve([]);
      case 4: return late.promise;
      case 5: return Promise.resolve([second]);
      default: throw new Error("Unexpected list read");
    }
  });
  const {I18nProvider} = await import("./i18n");
  const panel = (open: boolean) => <I18nProvider language="en-US">{open && <BrowserPanel root={root} sessionId={sessionId}/>}</I18nProvider>;
  const view = render(panel(true));
  await screen.findByRole("combobox");
  view.rerender(panel(false));
  view.rerender(panel(true));
  const label = { name:"Retry \u00b7 Browser tab" };
  const retry = await screen.findByRole<HTMLButtonElement>("button",label);
  retry.focus();
  await act(async () => { fireEvent.click(retry); });
  const empty = screen.getByRole("status");
  expect(empty.textContent).toBe("This conversation has no browser tabs yet.");
  expect(document.activeElement).toBe(empty);
  await act(async () => { tabsChanged(); });
  expect(document.activeElement).toBe(empty);
  expect(empty.textContent).toBe("Loading\u2026");
  await act(async () => { late.reject(new Error("The later list read failed")); });
  const nextRetry = screen.getByRole<HTMLButtonElement>("button",label);
  expect(screen.getByRole("alert").textContent).toContain("The later list read failed");
  expect(screen.queryByRole("status")).toBeNull();
  expect(document.activeElement).toBe(nextRetry);
  const readCalls = () => browserPanel.mock.calls.filter(([, , command]) => command.operation === "list").length;
  expect(readCalls()).toBe(4);

  await act(async () => { fireEvent.click(nextRetry); });
  const selector = screen.getByRole<HTMLSelectElement>("combobox");
  expect(selector.value).toBe("b");
  expect(document.activeElement).toBe(selector);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(readCalls()).toBe(5);
  expect(browserPanel.mock.calls.every(([, , c]) => ["list","show","hide"].includes(c.operation))).toBe(true);
});

it("does not pull focus from outside the panel when a passive empty tab list refresh fails",async () => {
  const next = pending<PanelTab[]>();
  let reads = 0;
  const {tabsChanged} = install(command => command.operation === "list"
    ? ++reads === 1 ? Promise.resolve([]) : next.promise : undefined);
  render(<><BrowserPanel root={root} sessionId={sessionId}/><button type="button">Outside action</button></>);
  await screen.findByText("\u6b64\u4f1a\u8bdd\u5c1a\u65e0\u6d4f\u89c8\u5668\u6807\u7b7e\u9875\u3002");
  screen.getByRole("status").focus();
  await act(async () => { tabsChanged(); });
  const outside = screen.getByRole("button",{name:"Outside action"});
  outside.focus();
  await act(async () => { next.reject(new Error("List refresh failure")); });
  expect(screen.getByRole("alert").textContent).toContain("List refresh failure");
  expect(screen.getByRole("button",{name:"\u91cd\u8bd5 \u00b7 \u6d4f\u89c8\u5668\u6807\u7b7e\u9875"})).toBeTruthy();
  expect(document.activeElement).toBe(outside);
});

it.each([
  ["zh-CN","正在加载视图…","重新加载","关闭标签页"],
  ["en-US","Loading view…","Reload","Close tab"],
] as const)("distinguishes a ready inventory from the selected view's first pending display in %s",async(language,waiting,reloadLabel,closeLabel)=>{
  const { I18nProvider }=await import("./i18n");
  const placement=pending<unknown>();
  const {browserPanel}=install(command=>command.operation==="show"?placement.promise:undefined);
  render(<I18nProvider language={language}><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const picker=await screen.findByRole<HTMLSelectElement>("combobox");
  expect(picker.value).toBe(first.id);
  expect(screen.getByRole("status").textContent).toBe(waiting);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("button",{name:reloadLabel}).getAttribute("aria-disabled")).toBeNull();
  expect((screen.getByRole("button",{name:closeLabel}) as HTMLButtonElement).disabled).toBe(false);
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation)).toEqual(["list","show"]);

  await act(async()=>placement.resolve([]));
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("combobox")).toBe(picker);
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation)).toEqual(["list","show"]);
});

it("replaces the first display wait with its existing error and never claims the tab list is empty",async()=>{
  const placement=pending<unknown>();
  const {browserPanel}=install(command=>command.operation==="show"?placement.promise:undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker=await screen.findByRole<HTMLSelectElement>("combobox");
  expect(screen.getByRole("status").textContent).toBe("正在加载视图…");
  await act(async()=>placement.reject(new Error("The test surface was not placed.")));
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("The test surface was not placed.");
  expect(screen.getByRole("combobox")).toBe(picker);
  expect(screen.queryByText("此会话尚无浏览器标签页。")).toBeNull();
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation)).toEqual(["list","show"]);
});

it("does not show a first-display placeholder during a later position update on a confirmed tab",async()=>{
  const update=pending<unknown>();
  let placements=0;
  const {browserPanel}=install(command=>command.operation==="show" && ++placements===2?update.promise:undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker=await screen.findByRole<HTMLSelectElement>("combobox");
  await act(async()=>resize());
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.getByRole("combobox")).toBe(picker);
  await act(async()=>update.resolve([]));
  expect(screen.queryByRole("status")).toBeNull();
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation)).toEqual(["list","show","show"]);
});

it("does not claim a display is pending when there is no usable viewport rectangle",async()=>{
  const {browserPanel}=install(()=>undefined);
  vi.mocked(HTMLElement.prototype.getBoundingClientRect).mockReturnValue({
    x:0,y:0,top:0,left:0,bottom:0,right:0,width:0,height:0,toJSON:()=>({}),
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  await screen.findByRole("combobox");
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation)).toEqual(["list","hide"]);
});

it("does not clear the selected tab's first display wait when the prior tab settles",async()=>{
  const a=pending<unknown>(), b=pending<unknown>();
  const {browserPanel}=install(command=>command.operation==="show"?(command.tab===first.id?a.promise:b.promise):undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker=await screen.findByRole<HTMLSelectElement>("combobox");
  expect(screen.getByRole("status").textContent).toBe("正在加载视图…");
  await act(async()=>{fireEvent.change(picker,{target:{value:second.id}});});
  expect(picker.value).toBe(second.id);
  await act(async()=>a.resolve([]));
  expect(screen.getByRole("status").textContent).toBe("正在加载视图…");
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async()=>b.reject(new Error("Only the second test surface failed to display.")));
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("Only the second test surface failed to display.");
  expect(picker.value).toBe(second.id);
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation)).toEqual(["list","show","hide","show"]);
});

it("keeps an explicit Close rejection observable when the user attempts conflicting actions on the closing tab",async()=>{
  const closing=pending<unknown>();
  const tabs=[{...first,canGoForward:true},second];
  let reads=0, aReloads=0;
  const {browserPanel,tabsChanged}=install(command=>{
    if(command.operation==="list")return ++reads===2
      ? Promise.reject(new Error("The test tab list could not be read.")) : Promise.resolve(tabs);
    if(command.operation==="close"&&command.tab===first.id)return closing.promise;
    if(command.operation==="reload"&&command.tab===first.id&&++aReloads===1)
      return Promise.reject(new Error("The earlier test reload failed."));
  });
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker=await screen.findByRole<HTMLSelectElement>("combobox");
  const back=screen.getByRole("button",{name:"后退"});
  const forward=screen.getByRole("button",{name:"前进"});
  const reload=screen.getByRole("button",{name:"重新加载"});
  const close=screen.getByRole("button",{name:"关闭标签页"});
  const actions=()=>browserPanel.mock.calls.map(([, , command])=>command)
    .filter(command=>["back","forward","reload","close"].includes(command.operation));

  await act(async()=>{fireEvent.click(reload);});
  expect(screen.getByRole("alert").textContent).toContain("The earlier test reload failed.");
  await act(async()=>{
    fireEvent.click(close);
    // Direct events still reach aria-disabled controls; the handler must also guard them.
    fireEvent.click(back); fireEvent.click(forward); fireEvent.click(reload);
  });
  expect(screen.queryByRole("alert")).toBeNull();

  await act(async()=>tabsChanged());
  expect(screen.getByRole("alert").textContent).toContain("The test tab list could not be read.");
  await act(async()=>{fireEvent.click(screen.getByRole("button",{name:"重试 · 浏览器标签页"}));});
  expect(screen.queryByRole("alert")).toBeNull();
  expect(reads).toBe(3);

  await act(async()=>{fireEvent.change(picker,{target:{value:second.id}});});
  expect(picker.value).toBe(second.id);
  expect(reload.getAttribute("aria-disabled")).toBeNull();
  await act(async()=>{fireEvent.click(reload);});
  await act(async()=>{fireEvent.change(picker,{target:{value:first.id}});});
  const ariaWhileClosing=[back,forward,reload].map(button=>button.getAttribute("aria-disabled"));

  await act(async()=>closing.reject(new Error("The test Close was not accepted.")));
  expect(screen.queryByRole("alert")?.textContent ?? "").toContain("The test Close was not accepted.");
  expect(ariaWhileClosing).toEqual(["true","true","true"]);
  expect([back,forward,reload].map(button=>button.getAttribute("aria-disabled"))).toEqual([null,null,null]);
  expect(actions()).toEqual([
    {operation:"reload",tab:first.id},{operation:"close",tab:first.id},{operation:"reload",tab:second.id},
  ]);

  await act(async()=>{fireEvent.click(reload);});
  expect(screen.queryByRole("alert")).toBeNull();
  expect(actions().at(-1)).toEqual({operation:"reload",tab:first.id});
});

it("keeps the closing tab's navigation unavailable until the authoritative list retires it after Close succeeds",async()=>{
  const closing=pending<unknown>();
  let tabs:PanelTab[]=[first,second];
  const {browserPanel,tabsChanged}=install(command=>command.operation==="list"?Promise.resolve(tabs)
    :command.operation==="close"?closing.promise:undefined);
  render(<BrowserPanel root={root} sessionId={sessionId}/>);
  const picker=await screen.findByRole<HTMLSelectElement>("combobox");
  const close=screen.getByRole("button",{name:"关闭标签页"});
  const reload=screen.getByRole("button",{name:"重新加载"});
  const actions=()=>browserPanel.mock.calls.map(([, , command])=>command)
    .filter(command=>["back","forward","reload","close"].includes(command.operation));

  await act(async()=>{fireEvent.click(close); closing.resolve([]);});
  await act(async()=>tabsChanged());
  expect(picker.value).toBe(first.id);
  await act(async()=>{fireEvent.click(reload);});
  expect(actions()).toEqual([{operation:"close",tab:first.id}]);
  expect(reload.getAttribute("aria-disabled")).toBe("true");

  await act(async()=>{tabs=[second];tabsChanged();});
  expect(picker.value).toBe(second.id);
  expect(reload.getAttribute("aria-disabled")).toBeNull();
  await act(async()=>{fireEvent.click(reload);});
  expect(actions()).toEqual([{operation:"close",tab:first.id},{operation:"reload",tab:second.id}]);
});


it.each([false,true])("preserves keyboard continuity when the last Back step finishes (user moved=%s)",async moved=>{
  const receipt=pending<PanelTab[]>();
  const afterBack={...first,canGoBack:false,canGoForward:true};
  const {browserPanel}=install(command=>{
    if(command.operation==="list")return Promise.resolve([first,second]);
    if(command.operation==="back")return receipt.promise;
  });
  const {I18nProvider}=await import("./i18n");
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const chooser=await screen.findByRole<HTMLSelectElement>("combobox");
  const back=screen.getByRole<HTMLButtonElement>("button",{name:"Back"});
  const reload=screen.getByRole<HTMLButtonElement>("button",{name:"Reload"});
  expect(back.disabled).toBe(false);
  back.focus();
  // Native Enter activation leads to a click; focus is already on the button.
  await act(async()=>fireEvent.click(back,{detail:0}));
  expect(back.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(back);
  if(moved)chooser.focus();
  await act(async()=>receipt.resolve([afterBack,second]));
  expect(back.disabled).toBe(true);
  expect(reload.hasAttribute("aria-disabled")).toBe(false);
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation).filter(op=>op!=="show"&&op!=="hide"))
    .toEqual(["list","back"]);
  expect(document.activeElement).toBe(moved?chooser:reload);
});


it.each(["retained","moved","other tab","preexisting read"])("hands off keyboard focus after the authoritative list exhausts Back before its ACK (%s)",async mode=>{
  const receipt=pending<PanelTab[]>(),listing=pending<PanelTab[]>();
  const afterBack={...first,canGoBack:false,canGoForward:true};
  let reads=0;
  const {browserPanel,tabsChanged}=install(command=>{
    if(command.operation==="list")return ++reads===1?Promise.resolve([first,second]):listing.promise;
    if(command.operation==="back")return receipt.promise;
  });
  const {I18nProvider}=await import("./i18n");
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={sessionId}/></I18nProvider>);
  const chooser=await screen.findByRole<HTMLSelectElement>("combobox");
  const back=screen.getByRole<HTMLButtonElement>("button",{name:"Back"});
  const reload=screen.getByRole<HTMLButtonElement>("button",{name:"Reload"});
  back.focus();
  await act(async()=>{
    if(mode==="preexisting read")tabsChanged();
    fireEvent.click(back,{detail:0});
    if(mode!=="preexisting read")tabsChanged();
  });
  expect(back.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(back);
  if(mode==="moved"||mode==="other tab")chooser.focus();
  if(mode==="other tab")fireEvent.change(chooser,{target:{value:second.id}});
  await act(async()=>listing.resolve([afterBack,second]));
  expect(back.disabled).toBe(mode!=="other tab");
  expect(document.activeElement).toBe(mode==="retained"?reload:mode==="preexisting read"?back:chooser);
  await act(async()=>receipt.resolve([first,second]));
  expect(back.disabled).toBe(mode!=="other tab");
  expect(chooser.value).toBe(mode==="other tab"?second.id:first.id);
  expect(document.activeElement).toBe(mode==="retained"?reload:mode==="preexisting read"?back:chooser);
  expect(browserPanel.mock.calls.map(([, , command])=>command.operation).filter(op=>op!=="show"&&op!=="hide"))
    .toEqual(mode==="preexisting read"?["list","list","back"]:["list","back","list"]);
});
