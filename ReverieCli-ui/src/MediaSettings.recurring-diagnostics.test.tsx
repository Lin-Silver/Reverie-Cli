// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const title = "媒体配置兼容性";
const warning = { field: "text_to_image.base_url", code: "synthetic_recurring_warning" };
const valid = structuredClone(native.settings.settings);
const warned = { ...valid, media: { ...valid.media, diagnostics: [warning] } };
const malformed = { ...valid, media: { ...valid.media, diagnostics: null } };
type Fixture = typeof valid | typeof warned | typeof malformed;
function setup(snapshots: Fixture[]) {
  let readIndex = 0;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") {
      if (readIndex >= snapshots.length) throw Error("Unexpected extra settings read");
      return { type: "settings", settings: structuredClone(snapshots[readIndex++]) };
    }
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<MediaSettings projectRoot="C:/fixture" />);
  return request;
}
async function ready() {
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
}
async function dismissInitial() {
  const dialog = await screen.findByRole("dialog", { name: title });
  expect(within(dialog).getByText(/synthetic_recurring_warning/)).toBeTruthy();
  await ready();
  fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
  expect(screen.queryByRole("dialog")).toBeNull();
}
async function reload() {
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await ready();
}
const pass = ["listSettings", "getImageModelSources", "getVideoModelSources"];

it("does not nag for the same persisting warning, but shows a genuinely recurring identical warning after a verified clean read", async () => {
  const request = setup([warned, warned, valid, warned]);
  await dismissInitial();
  await reload();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button", { name: title })).toBeTruthy();
  await reload();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByRole("button", { name: title })).toBeNull();
  await reload();
  const recurring = await screen.findByRole("dialog", { name: title });
  expect(within(recurring).getByText(/synthetic_recurring_warning/)).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...pass, ...pass, ...pass, ...pass]);
});

it("does not treat a malformed empty-looking readback as resolution or reset the previously dismissed warning", async () => {
  const request = setup([warned, malformed, warned]);
  await dismissInitial();
  await reload();
  expect(screen.getByRole("alert").textContent).toContain("媒体配置读取结果不完整，请重新读取配置。");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button", { name: title })).toBeTruthy();
  await reload();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button", { name: title })).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...pass, "listSettings", ...pass]);
});

