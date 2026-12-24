// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { BrowserPanelCommand, PanelTab } from "../electron/desktop-browser";
import { BrowserPanel } from "./BrowserPanel";
import { I18nProvider } from "./i18n";

const root = "C:/synthetic-ui-only";
const session = "synthetic-session";
const staleEn = "The last confirmed tab list was empty. The current list is unconfirmed.";
const staleZh = "\u4e0a\u6b21\u786e\u8ba4\u7684\u6807\u7b7e\u5217\u8868\u4e3a\u7a7a\u3002\u5f53\u524d\u5217\u8868\u5c1a\u672a\u786e\u8ba4\u3002";
const confirmedEmpty = "This conversation has no browser tabs yet.";

function install(initialError?: Error) {
  let error = initialError;
  let changed: (() => void) | undefined;
  const browserPanel = vi.fn((project: string, owner: string, command: BrowserPanelCommand) => {
    expect(project).toBe(root);
    expect(owner).toBe(session);
    if (command.operation !== "list") throw new Error("Unallowed operation in passive empty-list test");
    return error ? Promise.reject(error) : Promise.resolve([] as PanelTab[]);
  });
  vi.stubGlobal("reverie", {browserPanel, onEvent(fn: (event: {type: string}) => void) {
    changed = () => fn({type:"browser.tabsChanged"});
    return () => { changed = undefined; };
  }});
  return {
    browserPanel,
    result(next?: Error) { error = next; changed?.(); }
  };
}

function describedBy(element: HTMLElement) {
  const ids = element.getAttribute("aria-describedby")?.split(/\s+/) ?? [];
  return ids.map(id => document.getElementById(id)?.textContent);
}

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it("distinguishes a prior confirmed empty list from an unknown current list and provides its retry description", async () => {
  const h = install();
  const ui = render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={session}/></I18nProvider>);
  await screen.findByText(confirmedEmpty);
  await act(async () => h.result(new Error("Synthetic read failed")));
  const retry = screen.getByRole("button", { name: /Retry/ });
  expect(screen.getByRole("alert").textContent).toContain("Synthetic read failed");
  expect(screen.queryByText(confirmedEmpty)).toBeNull();
  expect(screen.getByText(staleEn)).toBeTruthy();
  expect(describedBy(retry)).toContain(staleEn);
  retry.focus();
  const before = h.browserPanel.mock.calls.length;
  ui.rerender(<I18nProvider language="zh-CN"><BrowserPanel root={root} sessionId={session}/></I18nProvider>);
  expect(screen.getByText(staleZh)).toBeTruthy();
  expect(describedBy(retry)).toContain(staleZh);
  expect(document.activeElement).toBe(retry);
  expect(h.browserPanel.mock.calls.length).toBe(before);
  ui.rerender(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={session}/></I18nProvider>);
  await act(async () => h.result());
  expect(screen.queryByText(staleEn)).toBeNull();
  expect(screen.getByText(confirmedEmpty)).toBeTruthy();
  expect(document.activeElement).toBe(screen.getByRole("status"));
  expect(h.browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(["list","list","list"]);
});

it("does not invent a last-confirmed empty result for an initial list failure", async () => {
  const h = install(new Error("Synthetic first read failed"));
  render(<I18nProvider language="en-US"><BrowserPanel root={root} sessionId={session}/></I18nProvider>);
  await screen.findByRole("alert");
  const retry = screen.getByRole("button",{name:/Retry/});
  expect(screen.queryByText(staleEn)).toBeNull();
  expect(screen.queryByText(confirmedEmpty)).toBeNull();
  expect(describedBy(retry)).toEqual([]);
  await act(async () => h.result());
  expect(screen.getByText(confirmedEmpty)).toBeTruthy();
  expect(h.browserPanel.mock.calls.map(([, , command]) => command.operation)).toEqual(["list","list"]);
});