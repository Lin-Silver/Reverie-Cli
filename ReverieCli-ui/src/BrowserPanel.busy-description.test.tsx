// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { BrowserPanelCommand, PanelTab } from "../electron/desktop-browser";
import { BrowserPanel } from "./BrowserPanel";
import { I18nProvider } from "./i18n";

const root = "C:/synthetic-browser-ui-only";
const session = "synthetic-session";
const first = { id: "a", title: "Sample A", url: "https://fixture.invalid/a", busy: true,
  canGoBack: true, canGoForward: true } satisfies PanelTab;
const second = { ...first, id: "b", title: "Sample B", busy: false };
const busyZh = "当前标签页暂不能后退、前进或重新加载。";
const busyEn = "Back, Forward and Reload are currently unavailable on this tab.";

function install(initial: PanelTab[]) {
  let items = initial;
  let error: Error | undefined;
  let changed: (() => void) | undefined;
  const browserPanel = vi.fn((project: string, owner: string, command: BrowserPanelCommand) => {
    expect(project).toBe(root);
    expect(owner).toBe(session);
    switch (command.operation) {
      case "list": return error ? Promise.reject(error) : Promise.resolve(items);
      case "show": case "hide": return Promise.resolve([]);
      default: throw new Error("Forbidden operation in passive browser display test");
    }
  });
  vi.stubGlobal("reverie", {browserPanel, onEvent(fn: (e: {type:string}) => void) {
    changed = () => fn({type: "browser.tabsChanged"});
    return () => { changed = undefined; };
  }});
  vi.stubGlobal("ResizeObserver",class {observe() {} disconnect() {}});
  vi.spyOn(HTMLElement.prototype,"getBoundingClientRect").mockReturnValue({
    x:0,y:0,top:0,left:0,right:100,bottom:100,width:100,height:100,toJSON:()=>({})
  });
  return {
    browserPanel,
    setTabs(next: PanelTab[]) { items = next; error = undefined; changed?.(); },
    fail(failure: Error) { error = failure; changed?.(); },
  };
}
function description(element: HTMLElement) {
  return (element.getAttribute("aria-describedby") ?? "").split(/\s+/).filter(Boolean)
    .map(id => document.getElementById(id)?.textContent);
}

afterEach(()=> {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals();});
it("associates the selected busy tab with the actual unavailable actions, then clears its reason without replacing the focus", async () => {
  const h = install([first, second]);
  render(<BrowserPanel root={root} sessionId={session}/>);
  const chooser = await screen.findByRole("combobox");
  const back = screen.getByRole("button",{name:"后退"});
  const forward = screen.getByRole("button",{name:"前进"});
  const reload = screen.getByRole("button",{name:"重新加载"});
  chooser.focus();
  for (const element of [chooser,back,forward,reload]) expect(description(element)).toContain(busyZh);
  const region = document.querySelector('[aria-live="polite"]');
  expect(region?.textContent).toBe(busyZh);
  await act(async () => h.setTabs([{...first,busy:false},{...second,busy:true}]));
  expect(document.querySelector('[aria-live="polite"]')).toBe(region);
  expect(region?.textContent).toBe("");
  for (const element of [chooser,back,forward,reload]) expect(description(element)).not.toContain(busyZh);
  expect(document.activeElement).toBe(chooser);
  expect(h.browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(["list","show","list"]);
});

it("keeps the stale confirmed-list and busy reasons independently and localizes both without requesting anything new", async () => {
  const h = install([first, second]);
  const view = render(<I18nProvider language="zh-CN"><BrowserPanel root={root} sessionId={session}/></I18nProvider>);
  const chooser = await screen.findByRole("combobox");
  await act(async () => h.fail(Error("Synthetic list error")));
  expect(description(chooser)).toContain(busyZh);
  expect(description(chooser)).toContain("显示上次成功读取的标签列表。");
  const before = h.browserPanel.mock.calls.length;
  view.rerender(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={session}/></I18nProvider>);
  expect(description(chooser)).toContain(busyEn);
  expect(description(chooser)).toContain("Showing the last confirmed tab list.");
  expect(h.browserPanel.mock.calls.length).toBe(before);
  await act(async () => h.setTabs([{...first,busy:false},second]));
  expect(description(chooser)).toEqual([]);
  expect(h.browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(["list","show","list","list"]);
});
