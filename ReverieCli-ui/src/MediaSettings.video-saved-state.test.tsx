// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";
import { I18nProvider, type UiLanguage } from "./i18n";

afterEach(() => cleanup());
const base = native.images.imageModels.sources[0];
const model = { ...base.models[0], id: "video-fixture", display_name: "video-fixture" };
const readActions = ["listSettings", "getImageModelSources", "getVideoModelSources"];

function setup(initialEnabled: boolean, empty: boolean) {
  const initial = structuredClone(native.settings.settings);
  Object.assign(initial.media.text_to_video, {
    enabled: initialEnabled, api_format: "agnes", base_url: "https://fixture.invalid/v1",
    default_model: empty ? "" : model.id, has_api_key: true,
  });
  const confirmed = structuredClone(initial);
  confirmed.media.text_to_video.enabled = true;
  confirmed.media.migration.config_digest = "synthetic-confirmed-readback";
  let reads = 0;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(reads++ ? confirmed : initial) };
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return {
      type: "video-models", videoModels: {
        active_source: "agnes",
        active_model: empty ? null : { id: model.id, display_name: model.display_name, source: "agnes", supports_edit: false },
        sources: [{
          ...base, id: "agnes", display_name: "Agnes video", enabled: reads > 1 || initialEnabled, selected_model_id: empty ? "" : model.id,
          models: empty ? [] : [model],
        }],
      },
    };
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

it.each([
  ["zh-CN", "重新读取配置", "视频连接", "启用连接", "视频连接: 已禁用", "选择模型 video-fixture"],
  ["en-US", "Reload configuration", "Video connection", "Enable connection", "Video connection: Disabled", "Choose model video-fixture"],
] as const)("reflects the saved-disabled video state independently of the unsaved toggle until confirmed readback (%s)", async (language, reload, name, enable, disabled, modelLabel) => {
  const request = setup(false, false);
  render(<I18nProvider language={language as UiLanguage}><MediaSettings projectRoot="C:/fixture" /></I18nProvider>);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: reload }).disabled).toBe(false));
  fireEvent.click(screen.getByRole("tab", { name }));
  const video = within(screen.getByRole("tabpanel", { name }));
  expect(video.getByRole("button", { name: modelLabel })).toBeTruthy();
  const checkbox = video.getByRole<HTMLInputElement>("checkbox", { name: enable });
  expect(checkbox.checked).toBe(false);
  expect(video.getByText(disabled).getAttribute("role")).toBe("status");
  fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(true);
  expect(video.getByText(disabled).getAttribute("role")).toBe("status");
  expect(request.mock.calls.map(([action]) => action)).toEqual(readActions);
  fireEvent.click(screen.getByRole("button", { name: reload }));
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: reload }).disabled).toBe(false));
  const reloaded = within(screen.getByRole("tabpanel", { name }));
  expect(reloaded.getByRole<HTMLInputElement>("checkbox", { name: enable }).checked).toBe(true);
  expect(reloaded.queryByText(disabled)).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...readActions, ...readActions]);
});

it("does not report saved-enabled video as disabled merely because its directory is empty or the visible draft is unchecked", async () => {
  const request = setup(true, true);
  render(<MediaSettings projectRoot="C:/fixture" />);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
  fireEvent.click(screen.getByRole("tab", { name: "视频连接" }));
  const video = within(screen.getByRole("tabpanel", { name: "视频连接" }));
  const checkbox = video.getByRole<HTMLInputElement>("checkbox", { name: "启用连接" });
  expect(checkbox.checked).toBe(true);
  expect(video.queryByText("视频连接: 已禁用")).toBeNull();
  expect(video.getByText(/当前目录未返回模型条目/)).toBeTruthy();
  fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(false);
  expect(video.queryByText("视频连接: 已禁用")).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual(readActions);
});

