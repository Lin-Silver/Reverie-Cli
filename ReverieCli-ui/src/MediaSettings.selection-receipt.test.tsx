// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
type Kind = "text_to_image" | "text_to_video";
type Fault = "selected-id" | "selected-source" | "catalogue-active-model" | "source-selected-id" | "settings-default" | "settings-readback" | "none";
const oldId = "old-fixture";
const newId = "selected-fixture";
const success = "默认媒体模型已保存。";
const unconfirmed = "默认媒体模型保存结果未确认，请重新读取配置。";

function setup(kind: Kind, fault: Fault) {
  const source = kind === "text_to_image" ? "openai" : "agnes";
  const base = native.images.imageModels.sources[0];
  const initialSettings = structuredClone(native.settings.settings);
  const selectedSettings = structuredClone(initialSettings);
  Object.assign(initialSettings.media[kind], { default_model: oldId, api_format: source });
  Object.assign(selectedSettings.media[kind], { default_model: newId, api_format: source });
  const model = (id: string) => ({ ...base.models[0], display_name: id, id });
  const activeModel = (id: string, selectedSource: string = source) => ({ id, display_name: id, source: selectedSource, supports_edit: false });
  const catalogue = (id: string, selectedId = id) => ({
    ...native.images.imageModels,
    active_source: source,
    active_model: activeModel(id),
    sources: [{ ...base, id: source, selected_model_id: selectedId, models: [model(oldId), model(newId)] }],
  });
  let selected = false;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") {
      if (selected && fault === "settings-readback") throw Error("Synthetic settings readback failed");
      return { type: "settings", settings: structuredClone(selected && fault !== "settings-default" ? selectedSettings : initialSettings) };
    }
    if (action === "getImageModelSources") return { type: "image-models", imageModels: kind === "text_to_image" ? catalogue(oldId) : { active_source: "openai", active_model: null, sources: [] } };
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: kind === "text_to_video" ? catalogue(oldId) : { active_source: "openai", active_model: null, sources: [] } };
    if (action === (kind === "text_to_image" ? "selectImageModel" : "selectVideoModel")) {
      selected = true;
      const selectedResult = activeModel(fault === "selected-id" ? oldId : newId, fault === "selected-source" ? "other-source" : source);
      const returnedCatalogue = catalogue(fault === "catalogue-active-model" ? oldId : newId, fault === "source-selected-id" ? oldId : newId);
      return kind === "text_to_image" ? { type: "image-model.selected", selected: selectedResult, imageModels: returnedCatalogue } : { type: "video-model.selected", selected: selectedResult, videoModels: returnedCatalogue };
    }
    throw Error("Unexpected mock action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

async function open(kind: Kind, fault: Fault) {
  const request = setup(kind, fault);
  render(<MediaSettings projectRoot="C:/fixture" />);
  await waitFor(() => expect((screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled).toBe(false));
  const tab = kind === "text_to_image" ? "图片连接" : "视频连接";
  fireEvent.click(screen.getByRole("tab", { name: tab }));
  const panel = within(screen.getByRole("tabpanel", { name: tab }));
  fireEvent.click(await panel.findByRole("button", { name: "选择模型 " + newId }));
  await waitFor(() => expect((screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled).toBe(false));
  return { request, panel };
}

it.each([
  ["text_to_image", "selected-id"],
  ["text_to_video", "selected-source"],
  ["text_to_image", "catalogue-active-model"],
  ["text_to_video", "source-selected-id"],
  ["text_to_image", "settings-default"],
] as const)("does not claim a completed %s selection with a conflicting %s", async (kind, fault) => {
  const { request, panel } = await open(kind, fault);
  expect(screen.queryByText(success)).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(unconfirmed);
  expect(panel.queryByRole("button", { name: "选择模型 " + newId })).toBeNull();
  const actions = request.mock.calls.map(([action]) => action);
  expect(actions.filter(action => action === "selectImageModel" || action === "selectVideoModel")).toHaveLength(1);
  expect(actions.filter(action => action === "getImageModelSources" || action === "getVideoModelSources")).toHaveLength(2);
  expect(actions.filter(action => action === "listSettings")).toHaveLength(2);
});

it.each(["text_to_image", "text_to_video"] as const)("acknowledges %s selection only when exact model, source, catalogue and current setting agree", async kind => {
  const { panel, request } = await open(kind, "none");
  expect(screen.getByText(success)).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  await waitFor(() => expect((panel.getByLabelText("默认模型") as HTMLInputElement).value).toBe(newId));
  expect(panel.getByRole("button", { name: "选择模型 " + newId }).getAttribute("aria-pressed")).toBe("true");
  expect(request.mock.calls.filter(([action]) => action === "selectImageModel" || action === "selectVideoModel")).toHaveLength(1);
});

it("reports the real configuration readback failure after an exact selection receipt without claiming current success", async () => {
  const { panel, request } = await open("text_to_image", "settings-readback");
  expect(screen.queryByText(success)).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("Synthetic settings readback failed");
  expect(panel.queryByRole("button", { name: "选择模型 " + newId })).toBeNull();
  expect(request.mock.calls.filter(([action]) => action === "selectImageModel")).toHaveLength(1);
});
