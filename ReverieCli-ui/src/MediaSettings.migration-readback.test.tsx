// @vitest-environment jsdom
import { Component, type ReactNode } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const initial = native.incompatible.settings;
const media = initial.media;
const incomplete = "媒体配置读取结果不完整，请重新读取配置。";
const unavailable = "当前内核未提供媒体配置接口。";
const complete = "媒体配置迁移已完成。";
const unsuccessful = "兼容检查已完成，仍有需要处理的诊断。";

class Boundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() { return this.state.failed ? <div data-testid="boundary">Synthetic boundary</div> : this.props.children; }
}
function setup(receipt: unknown, failure?: Error) {
  const refreshed = structuredClone(initial);
  refreshed.media.migration.config_digest = "freshly-inspected-digest";
  let reads = 0;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    switch (action) {
      case "listSettings": return { type: "settings", settings: structuredClone(reads++ ? refreshed : initial) };
      case "getImageModelSources": return structuredClone(native.images);
      case "getVideoModelSources": return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
      case "migrateMediaConfig": if (failure) throw failure; return structuredClone(receipt);
      default: throw Error("Unexpected mock action " + action);
    }
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<Boundary><MediaSettings projectRoot="C:/fixture" /></Boundary>);
  return request;
}
const dialogName = "媒体配置兼容性";
const retryName = "重新检查兼容配置";
async function readyDialog() {
  const dialog = await screen.findByRole("dialog", { name: dialogName });
  await waitFor(() => expect(within(dialog).getByRole<HTMLButtonElement>("button", { name: retryName }).disabled).toBe(false));
  return dialog;
}
async function clickRetry() {
  const dialog = await readyDialog();
  fireEvent.click(within(dialog).getByRole("button", { name: retryName }));
  await waitFor(() => {
    const live = screen.queryByRole("dialog", { name: dialogName });
    expect(screen.queryByTestId("boundary") || !live || !within(live).getByRole<HTMLButtonElement>("button", { name: "关闭" }).disabled).toBeTruthy();
  });
}
const malformed = [
  ["missing settings", {}, incomplete],
  ["missing video", { settings: { ...initial, media: { ...media, text_to_video: undefined } } }, incomplete],
  ["missing digest", { settings: { ...initial, media: { ...media, migration: { required: false } } } }, incomplete],
  ["missing diagnostics", { settings: { ...initial, media: { ...media, diagnostics: undefined } } }, incomplete],
  ["nonarray diagnostics", { settings: { ...initial, media: { ...media, diagnostics: "invalid" } } }, incomplete],
  ["missing media", { settings: { ...initial, media: undefined } }, unavailable],
] as const;
it.each(malformed)("keeps the previous compatibility view and blocks stale retry after %s", async (_name, receipt, message) => {
  const request = setup(receipt);
  await clickRetry();
  expect(screen.queryByTestId("boundary")).toBeNull();
  const dialog = screen.getByRole("dialog", { name: dialogName });
  expect(within(dialog).getByText(/legacy_local_unsupported/)).toBeTruthy();
  expect(within(dialog).getByRole("alert").textContent).toContain(message);
  expect(within(dialog).getByRole("status").textContent).toContain("结果未确认");
  expect(within(dialog).queryByText("当前配置已转换。重新检查不会启用不兼容连接，也不会请求模型服务。")).toBeNull();
  const retry = within(dialog).getByRole<HTMLButtonElement>("button", { name: retryName });
  expect(retry.disabled).toBe(true);
  fireEvent.click(retry);
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources", "migrateMediaConfig"]);
  expect(screen.queryByText(complete)).toBeNull();
  expect(screen.queryByText(unsuccessful)).toBeNull();
  fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
  expect(screen.getByRole("alert").textContent).toContain(message);
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("shows a thrown native failure in the current diagnostic dialog, with no automatic resend; a successful explicit read allows the existing retry again", async () => {
  const request = setup(undefined, Error("Synthetic compatibility receipt failure"));
  await clickRetry();
  const dialog = screen.getByRole("dialog", { name: dialogName });
  expect(within(dialog).getByRole("alert").textContent).toContain("Synthetic compatibility receipt failure");
  expect(within(dialog).getByRole<HTMLButtonElement>("button", { name: retryName }).disabled).toBe(true);
  fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
  fireEvent.click(screen.getByRole("button", { name: dialogName }));
  expect(within(screen.getByRole("dialog", { name: dialogName })).getByRole<HTMLButtonElement>("button", { name: retryName }).disabled).toBe(true);
  fireEvent.click(within(screen.getByRole("dialog", { name: dialogName })).getByRole("button", { name: "关闭" }));
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
  fireEvent.click(screen.getByRole("button", { name: dialogName }));
  await readyDialog();
  expect(request.mock.calls.filter(([action]) => action === "migrateMediaConfig")).toHaveLength(1);
  fireEvent.click(within(screen.getByRole("dialog", { name: dialogName })).getByRole("button", { name: retryName }));
  await waitFor(() => expect(request.mock.calls.filter(([action]) => action === "migrateMediaConfig")).toHaveLength(2));
  expect(request).toHaveBeenLastCalledWith("migrateMediaConfig", { projectRoot: "C:/fixture", expectedDigest: "freshly-inspected-digest", confirmed: true });
});

it("does not claim migration complete on a structurally valid pending receipt even when diagnostic rows are empty", async () => {
  const request = setup({ settings: { ...initial, media: { ...media, diagnostics: [], migration: { required: true, config_digest: "pending-digest" } } } });
  await clickRetry();
  const dialog = screen.getByRole("dialog", { name: dialogName });
  expect(within(dialog).getByText("重试将按当前配置摘要执行兼容转换，不会请求模型服务。")).toBeTruthy();
  expect(within(dialog).getByRole("button", { name: "确认并重试兼容迁移" })).toBeTruthy();
  expect(screen.queryByText(complete)).toBeNull();
  expect(request.mock.calls.filter(([action]) => action === "migrateMediaConfig")).toHaveLength(1);
});

it("retains genuine complete receipt behavior for a valid cleared diagnostic list and required=false", async () => {
  const request = setup({ settings: { ...initial, media: { ...media, diagnostics: [], migration: { required: false, config_digest: "completed-digest" } } } });
  await clickRetry();
  expect(screen.queryByRole("dialog", { name: dialogName })).toBeNull();
  expect(screen.getByText(complete)).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(request.mock.calls.filter(([action]) => action === "migrateMediaConfig")).toHaveLength(1);
});

