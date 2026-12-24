// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import { PluginsView } from "./PluginsView";
import { usePlugins } from "./plugin-state";
import type { PluginRecord, PluginsState } from "./types";

afterEach(cleanup);
const trusted: PluginRecord = {
  id: "fixture-owned", name: "Read-only fixture", family: "extension", version: "2",
  enabled: true, trusted: true, status: "ready", status_label: "ready", protocol_status: "compatible",
  protocol_label: "compatible", command_count: 0, tool_count: 0, skill_count: 0, install_dir: "fixture",
  entry_path: "", candidates: [],
};
const disabled: PluginRecord = { ...trusted, enabled: false, trusted: false, status: "disabled", status_label: "disabled" };
const list = (revision: number, record: PluginRecord): { type: "plugins"; plugins: PluginsState } =>
  ({ type: "plugins", plugins: { revision, records: [record], summary: {} } });

it("marks retained status as unconfirmed after an older same-project inventory, and recovers on a newer read", async () => {
  const root = "fixture-project";
  let reads = 0;
  const publish = vi.fn();
  const responses = [list(2, trusted), list(1, { ...disabled, version: "1" }), list(3, { ...disabled, version: "3" })];
  const request = vi.fn(async (action: string) => {
    if (action === "listPlugins") return structuredClone(responses[reads++]);
    if (action === "inspectPlugin") return { type: "plugin.inspect", record: reads >= 3 ? disabled : trusted, active: null };
    throw new Error("Unexpected non-read-only action: " + action);
  });
  window.reverie = { request } as unknown as typeof window.reverie;
  function Panel() {
    const controller = usePlugins(true, root, publish);
    return <><button type="button" onClick={() => void controller.reload()}>Read current list</button><PluginsView controller={controller} /></>;
  }
  render(<I18nProvider language="en-US"><Panel /></I18nProvider>);
  const currentRow = () => screen.getByRole("button", { name: /Read-only fixture/ });
  const enabled = () => screen.getByRole("checkbox", { name: "Enable in this project" }) as HTMLInputElement;
  const trust = () => screen.getByRole("checkbox", { name: "Trust execution profile" }) as HTMLInputElement;
  const retry = screen.getByRole("button", { name: "Read current list" });
  const staleText = "Showing the last confirmed plugin list. The current list could not be verified.";
  await screen.findByRole("heading", { name: "Read-only fixture" });
  expect(within(currentRow()).getByText("2 · Enabled")).toBeTruthy();
  expect(enabled().checked && trust().checked).toBe(true);
  expect(screen.queryByText(staleText)).toBeNull();

  await act(async () => { fireEvent.click(retry); });
  const stale = await screen.findByText(staleText);
  expect(stale.getAttribute("role")).toBe("status");
  expect(enabled().getAttribute("aria-describedby")).toBe(stale.id);
  expect(trust().getAttribute("aria-describedby")).toBe(stale.id);
  expect(within(currentRow()).getByText("2 · Enabled")).toBeTruthy();
  expect(enabled().checked && trust().checked).toBe(true);
  expect(publish).toHaveBeenCalledTimes(1);

  await act(async () => { fireEvent.click(retry); });
  expect(within(currentRow()).getByText("3 · Disabled")).toBeTruthy();
  expect(enabled().checked || trust().checked).toBe(false);
  expect(enabled().getAttribute("aria-describedby")).toBeNull();
  expect(screen.queryByText(staleText)).toBeNull();
  expect(publish.mock.calls.map(args => args[0].revision)).toEqual([2,3]);
  expect(request.mock.calls.map(args => args[0])).toEqual(["listPlugins","inspectPlugin","listPlugins","listPlugins","inspectPlugin"]);
});
