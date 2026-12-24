// @vitest-environment jsdom
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";
import { I18nProvider } from "./i18n";

afterEach(() => cleanup());
const base = native.images.imageModels.sources[0];
const model = { ...base.models[0], id: "manual-fixture", display_name: "Manual fixture", metadata_source: "configured_default" };
const readActions = ["listSettings", "getImageModelSources", "getVideoModelSources"];

async function setup(status: unknown, includeModel: boolean, language: "zh-CN" | "en-US", noSources = false) {
  const settings = structuredClone(native.settings.settings);
  settings.media.text_to_image.enabled = true;
  settings.media.text_to_image.default_model = includeModel ? model.id : "";
  const source: Record<string, unknown> = {
    ...base, display_name: "Fixture source", enabled: true, selected_model_id: includeModel ? model.id : "",
    models: includeModel ? [model] : [],
  };
  if (status === undefined) delete source.catalog_current;
  else source.catalog_current = status;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings };
    if (action === "getImageModelSources") return { type: "image-models", imageModels: {
      active_source: "openai",
      active_model: includeModel ? { id: model.id, display_name: model.display_name, source: "openai", supports_edit: false } : null,
      sources: noSources ? [] : [source],
    }};
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: {
      active_source: "openai", active_model: null, sources: [],
    }};
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<I18nProvider language={language}><MediaSettings projectRoot="C:/fixture" /></I18nProvider>);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", {
    name: language === "en-US" ? "Reload configuration" : "重新读取配置",
  }).disabled).toBe(false));
  return { panel: within(screen.getByRole("tabpanel", { name: language === "en-US" ? "Image connection" : "图片连接" })), request };
}

it.each([
  [true, "Catalog cache matches the connection; live status has not been verified."],
  [false, "No matching catalog cache; live status has not been verified."],
  [undefined, "Catalog cache match unconfirmed; live status has not been verified."],
  ["true", "Catalog cache match unconfirmed; live status has not been verified."],
  [null, "Catalog cache match unconfirmed; live status has not been verified."],
] as const)("labels catalog_current %s without changing the returned card or querying upstream", async (state, label) => {
  const { panel, request } = await setup(state, true, "en-US");
  expect(panel.getByText("Fixture source: " + label)).toBeTruthy();
  expect(panel.getByRole("button", { name: "Choose model Manual fixture (manual-fixture)" }).getAttribute("aria-pressed")).toBe("true");
  expect(panel.getByText("Manually configured default model")).toBeTruthy();
  expect(panel.getByText("Generation capability unverified")).toBeTruthy();
  expect(panel.queryByText(/No model entries were returned/)).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual(readActions);
});

it.each([
  [true, "目录缓存与连接匹配；实时状态未验证。"],
  [false, "未找到匹配的目录缓存；实时状态未验证。"],
  [undefined, "目录缓存匹配状态未确认；实时状态未验证。"],
] as const)("accurately distinguishes empty projected entries from cache match (%s)", async (state, label) => {
  const { panel, request } = await setup(state, false, "zh-CN");
  expect(panel.getByText("Fixture source: " + label)).toBeTruthy();
  expect(panel.getByText(/当前目录未返回模型条目/)).toBeTruthy();
  expect(panel.queryByText(/当前没有缓存模型/)).toBeNull();
  expect(panel.queryByText("图片连接: 已禁用")).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual(readActions);
});

it("does not infer a missing cache from an empty list of sources", async () => {
  const { panel, request } = await setup(false, false, "en-US", true);
  expect(panel.getByText("Catalog cache match unconfirmed; live status has not been verified.")).toBeTruthy();
  expect(panel.getByText(/No model entries were returned/)).toBeTruthy();
  expect(panel.queryByText(/No matching catalog cache/)).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual(readActions);
});
