// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";
import { I18nProvider } from "./i18n";

afterEach(() => cleanup());

function setup(withTargetCases = false) {
  const source = structuredClone(native.images.imageModels.sources[0]);
  const base = source.models[0];
  const model = (id: string, metadata_source: string, output_modalities: string[]) =>
    ({ ...base, id, display_name: id, metadata_source, output_modalities, capability_verified: false });
  const olderModel = { ...base, id: "legacy-image", display_name: "legacy-image" };
  const { metadata_source: _source, capability_verified: _verified, ...legacy } = olderModel;
  const models = [
    model("manually-configured", "configured_default", ["image"]),
    model("catalog-image", "provider_catalog", ["image", "image", "audio", "unknown"]),
    model("catalog-no-output", "provider_catalog", []),
    legacy,
  ];
  if (withTargetCases) models.push(model("catalog-text", "provider_catalog", ["text"]), model("catalog-video", "provider_catalog", ["video"]));
  const videoModels = { active_source: "openai", active_model: null,
    sources: withTargetCases ? [{ ...source, selected_model_id: "", models }] : [] };
  const image = { ...native.images, imageModels: { ...native.images.imageModels, sources: [{ ...source, models }] } };
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(native.settings.settings) };
    if (action === "getImageModelSources") return image;
    if (action === "getVideoModelSources") return { type: "video-models", videoModels };
    if (action === "selectImageModel") return { type: "image-model.selected", imageModels: image.imageModels, selected: image.imageModels.active_model };
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

it.each([
  ["zh-CN", "选择模型", "手动配置的默认模型", "提供商目录条目", "目录条目来源未确认", "生成能力未验证", "提供商声明输出"],
  ["en-US", "Choose model", "Manually configured default model", "Provider catalog entry", "Catalog entry origin unconfirmed", "Generation capability unverified", "Provider-declared output"],
] as const)("discloses card-specific origin and unverified capability in %s without inferring from IDs", async (language, selectLabel, manualLabel, catalogLabel, unknownLabel, unverifiedLabel, declaredLabel) => {
  const request = setup();
  render(<I18nProvider language={language}><MediaSettings projectRoot="C:/fixture" /></I18nProvider>);
  const manual = await screen.findByRole("button", { name: selectLabel + " manually-configured" });
  function details(button: HTMLElement) { const id = button.getAttribute("aria-describedby"); return id ? document.getElementById(id) : null; }
  const manualDetails = details(manual);
  expect(manualDetails).toBeTruthy();
  expect(manualDetails?.textContent).toContain(manualLabel);
  expect(manualDetails?.textContent).toContain(unverifiedLabel);
  expect(manualDetails?.textContent).not.toContain(declaredLabel);
  const providerDetails = details(screen.getByRole("button", { name: selectLabel + " catalog-image" }));
  expect(providerDetails?.textContent).toContain(catalogLabel);
  expect(providerDetails?.textContent).toContain(unverifiedLabel);
  expect(providerDetails?.textContent).toContain(declaredLabel + ": image, audio");
  expect(providerDetails?.textContent).not.toContain("image, image");
  const noOutputDetails = details(screen.getByRole("button", { name: selectLabel + " catalog-no-output" }));
  expect(noOutputDetails?.textContent).toContain(catalogLabel);
  expect(noOutputDetails?.textContent).toContain(unverifiedLabel);
  expect(noOutputDetails?.textContent).not.toContain(declaredLabel);
  const unknownDetails = details(screen.getByRole("button", { name: selectLabel + " legacy-image" }));
  expect(unknownDetails?.textContent).toContain(unknownLabel);
  expect(unknownDetails?.textContent).toContain(unverifiedLabel);
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources"]);
  await waitFor(() => expect((manual as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(manual);
  await waitFor(() => expect(request).toHaveBeenCalledWith("selectImageModel", expect.objectContaining({ source: "openai", modelId: "manually-configured" })));
});


it.each(["zh-CN", "en-US"] as const)("explains undeclared output for the active image or video directory without filtering or selecting in %s", async language => {
  const en = language === "en-US", request = setup(true);
  render(<I18nProvider language={language}><MediaSettings projectRoot="C:/fixture" /></I18nProvider>);
  const cardName = (id: string) => (en ? "Choose model " : "选择模型 ") + id;
  for (const [target, title, alternate] of [["image", en ? "Image connection" : "图片连接", "catalog-video"], ["video", en ? "Video connection" : "视频连接", "catalog-image"]] as const) {
    if (target === "video") fireEvent.click(screen.getByRole("tab", {name:title}));
    const panel = within(await screen.findByRole("tabpanel", {name:title}));
    const targetName = en ? target : target === "image" ? "图片" : "视频";
    const unknown = en ? "No recognized output types were returned; " + targetName + " generation is unconfirmed."
      : "目录未返回可识别的输出类型，无法确认是否支持" + targetName + "生成。";
    const unlisted = en ? "The catalog does not list " + targetName + " output; this does not prove it is unsupported."
      : "目录未列出" + targetName + "输出，不代表模型不支持。";
    async function detail(id: string) {
      const card = await panel.findByRole("button", {name:cardName(id)});
      return document.getElementById(card.getAttribute("aria-describedby")!)?.textContent ?? "";
    }
    expect(await detail("catalog-no-output")).toContain(unknown);
    expect(await detail("catalog-text")).toContain(unlisted);
    expect(await detail(alternate)).toContain(unlisted);
    for (const id of [target === "image" ? "catalog-image" : "catalog-video", "manually-configured", "legacy-image"]) {
      const text = await detail(id);
      expect(text).not.toContain(unknown);expect(text).not.toContain(unlisted);
    }
  }
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources"]);
});
