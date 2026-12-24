// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type { TokenFilters, TokenStatisticsData } from "./types";

const projectRoot = "C:/fixture/token-options-only";
const project = { id: "project-a", name: "Fixture project", path: projectRoot };
const a = { id: "project-a::a", session_id: "a", name: "Old chat", project_id: project.id, project_name: project.name };
const b = { ...a, id: "project-a::b", session_id: "b", name: "Other chat" };
const request = vi.fn();
function report(filters: TokenFilters, sessions: typeof a[], projects = [project]) {
  const statistics: TokenStatisticsData = {
    filters, totals: { calls: 0, input_tokens: 0, uncached_input_tokens: 0, cached_input_tokens: 0, output_tokens: 0,
      total_tokens: 0, api_calls: 0, mixed_calls: 0, local_calls: 0, historical_calls: 0, unknown_cache_calls: 0, unpriced_calls: 0, costs: {} },
    models: [], daily: [], prices: {}, options: { projects, sessions, models: [] },
    timezone: "UTC", excluded_historical_calls: 0, warnings: [],
  };
  return { type: "token.statistics", statistics };
}
afterEach(() => { cleanup(); request.mockReset(); vi.restoreAllMocks(); vi.unstubAllGlobals(); Reflect.deleteProperty(window, "reverie"); });
const select = (label: string) => screen.getByRole("combobox", { name: label }) as HTMLSelectElement;
const exportButton = () => screen.getByRole("button", { name: "Export CSV" }) as HTMLButtonElement;

async function mount() {
  request.mockImplementation((action, payload) => {
    if (action === "exportTokenStatistics") return Promise.resolve({ type: "token.csv", filename: "Fixture.csv", content: "model,total_tokens\r\n" });
    if (action !== "getTokenStatistics") throw new Error("unexpected request");
    const { filters } = payload;
    return Promise.resolve(report(filters, filters.session === a.id && !filters.start ? [b] : [a,b]));
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot}/></I18nProvider>);
  await screen.findByRole("option", { name: "Fixture project · Old chat" });
}
it("keeps a removed conversation filter visibly selected instead of presenting all conversations while exporting its exact filter", async () => {
  await mount();
  await act(async () => { fireEvent.change(select("Conversation"), {target:{value:a.id}}); });
  expect(select("Conversation").value).toBe(a.id);
  expect(select("Conversation").selectedOptions[0]?.textContent).toBe(a.id + " (not in current options)");
  expect(select("Conversation").selectedOptions[0]?.disabled).toBe(true);
  expect(select("Conversation").options[0].textContent).toBe("All conversations");
  expect(exportButton().disabled).toBe(false);
  expect(request.mock.calls).toEqual([
    ["getTokenStatistics", {projectRoot,filters:{}}],
    ["getTokenStatistics", {projectRoot,filters:{session:a.id}}],
  ]);
  class MockURL extends URL {
    static createObjectURL = vi.fn(() => "blob:fixture-token-export");
    static revokeObjectURL = vi.fn();
  }
  vi.stubGlobal("URL", MockURL);
  const anchor = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  await act(async () => { fireEvent.click(exportButton()); });
  expect(anchor).toHaveBeenCalledTimes(1);
  expect(request.mock.calls.at(-1)).toEqual(["exportTokenStatistics", {projectRoot,filters:{session:a.id}}]);
  await act(async () => { fireEvent.change(select("Conversation"), {target:{value:""}}); });
  expect(select("Conversation").value).toBe("");
  expect(request.mock.calls.at(-1)).toEqual(["getTokenStatistics", {projectRoot,filters:{}}]);
});
it("retains a valid alternate conversation and switches only on explicit choice", async () => {
  await mount();
  await act(async () => { fireEvent.change(select("Conversation"), {target:{value:a.id}}); });
  await act(async () => { fireEvent.change(select("Conversation"), {target:{value:b.id}}); });
  expect(select("Conversation").value).toBe(b.id);
  expect(select("Conversation").selectedOptions[0]?.disabled).toBe(false);
  expect(select("Conversation").selectedOptions[0]?.textContent).toBe("Fixture project · Other chat");
  expect(request.mock.calls.at(-1)).toEqual(["getTokenStatistics", {projectRoot,filters:{session:b.id}}]);
});
it("still drops the old conversation filter on an explicit change of project", async () => {
  await mount();
  await act(async () => { fireEvent.change(select("Conversation"), {target:{value:a.id}}); });
  await act(async () => { fireEvent.change(select("Project"), {target:{value:project.id}}); });
  expect(select("Conversation").value).toBe("");
  expect(request.mock.calls.at(-1)).toEqual(["getTokenStatistics", {projectRoot,filters:{project:project.id}}]);
});

it("restores the ordinary label when the same stable ID returns from a later report", async () => {
  await mount();
  await act(async () => { fireEvent.change(select("Conversation"), {target:{value:a.id}}); });
  expect(select("Conversation").selectedOptions[0]?.disabled).toBe(true);
  await act(async () => { fireEvent.change(screen.getByLabelText("Start date (UTC)"), {target:{value:"2026-12-01"}}); });
  expect(select("Conversation").value).toBe(a.id);
  expect(select("Conversation").selectedOptions[0]?.disabled).toBe(false);
  expect(select("Conversation").selectedOptions[0]?.textContent).toBe("Fixture project " + String.fromCharCode(183) + " Old chat");
  expect(request.mock.calls.at(-1)).toEqual(["getTokenStatistics", {projectRoot,filters:{session:a.id,start:"2026-12-01"}}]);
});
async function mountIdentityOptions(sessions: typeof a[]) {
  request.mockImplementation((action, {filters}) => {
    if (action === "getTokenStatistics") return Promise.resolve(report(filters, sessions));
    if (action === "exportTokenStatistics") return Promise.resolve({ type: "token.csv", filename: "Fixture.csv", content: "session_id\r\n" });
    throw new Error("unexpected request");
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot}/></I18nProvider>);
  return await screen.findByRole("combobox", { name: "Conversation" }) as HTMLSelectElement;
}
it("distinguishes two same-named chats in the chooser and uses the selected exact ID for report and CSV", async () => {
  const sessions = [{...a, name:"Weekly sync"}, {...b, name:"Weekly   sync"}, {...a, id:"third", session_id:"third", name:"Other"}];
  const picker = await mountIdentityOptions(sessions);
  const simple = await screen.findByRole("option", {name:"Fixture project · Other"});
  expect(simple.getAttribute("value")).toBe("third");
  expect(await screen.findByRole("option", {name:"Fixture project · Weekly sync [project-a::a]"})).toHaveProperty("value", a.id);
  expect(await screen.findByRole("option", {name:"Fixture project · Weekly sync [project-a::b]"})).toHaveProperty("value", b.id);
  expect(request.mock.calls).toEqual([["getTokenStatistics", {projectRoot, filters:{}}]]);
  await act(async () => { fireEvent.change(picker, { target:{ value:b.id } }); });
  expect(request.mock.calls.at(-1)).toEqual(["getTokenStatistics", {projectRoot, filters:{session:b.id}}]);
  class MockURL extends URL {
    static createObjectURL = vi.fn(() => "blob:fixture-session-identity");
    static revokeObjectURL = vi.fn();
  }
  vi.stubGlobal("URL", MockURL);
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  await act(async () => { fireEvent.click(exportButton()); });
  expect(click).toHaveBeenCalledTimes(1);
  expect(request.mock.calls.at(-1)).toEqual(["exportTokenStatistics", {projectRoot, filters:{session:b.id}}]);
});
it("displays the returned filter ID when a historical title is whitespace, without changing the current filter", async () => {
  const picker = await mountIdentityOptions([{...a, name:" \t "}, b]);
  const blank = await screen.findByRole("option", {name:"Fixture project · project-a::a"});
  expect(blank.getAttribute("value")).toBe(a.id);
  expect(await screen.findByRole("option", {name:"Fixture project · Other chat"})).toBeTruthy();
  expect(picker.value).toBe("");
  expect(request.mock.calls).toEqual([["getTokenStatistics", {projectRoot, filters:{}}]]);
});
