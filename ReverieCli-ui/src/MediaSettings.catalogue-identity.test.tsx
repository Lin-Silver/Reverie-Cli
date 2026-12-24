// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const image = native.images.imageModels;
const source = image.sources[0];
const original = source.models[0];
const duplicate = { ...original, display_name: "Conflicting duplicate", metadata_source: "provider_catalog", output_modalities: ["video"] };
const newId = "next-image-model";
const next = { ...original, id: newId, display_name: newId };
const initialCatalogue = { ...image, sources: [{ ...source, models: [original, next] }] };
const videoModel = { ...original, id: "video-model", display_name: "video-model" };
const video = { active_source: "openai", active_model: null, sources: [{ ...source, selected_model_id: "", models: [videoModel] }] };
const invalid = "媒体模型目录读取结果不完整，请重新读取配置。";
const reads = ["listSettings", "getImageModelSources", "getVideoModelSources"];

function setup(catalogue: unknown, duplicateSelection = false) {
  const initial = structuredClone(native.settings.settings);
  const selected = structuredClone(initial);
  selected.media.text_to_image.default_model = newId;
  selected.media.migration.config_digest = "synthetic-selection-digest";
  let selectionSent = false;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(selectionSent ? selected : initial) };
    if (action === "getImageModelSources") return { type: "image-models", imageModels: structuredClone(catalogue) };
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: structuredClone(video) };
    if (action === "selectImageModel" && duplicateSelection) {
      selectionSent = true;
      const active = { ...image.active_model, id: newId, display_name: newId };
      return {
        type: "image-model.selected", selected: active,
        imageModels: { ...initialCatalogue, active_model: active, sources: [{ ...source, selected_model_id: newId, models: [original, next, { ...next, display_name: "Conflicting next" }] }] },
      };
    }
    throw Error("Unexpected mock action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<MediaSettings projectRoot="C:/fixture" />);
  return request;
}
async function ready() {
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
}
function switchTo(name: "图片连接" | "视频连接") {
  fireEvent.click(screen.getByRole("tab", { name }));
  return within(screen.getByRole("tabpanel", { name }));
}

it.each([
  ["same source model ID", { ...image, sources: [{ ...source, models: [original, duplicate] }] }],
  ["duplicate source ID", { ...image, sources: [source, { ...source, display_name: "Conflicting duplicate source", models: [next] }] }],
])("does not render an ambiguous current catalogue for %s or discard the valid sibling", async (_name, catalogue) => {
  const request = setup(catalogue);
  await ready();
  expect(screen.getByRole("alert").textContent).toContain("图片连接");
  expect(screen.getByRole("alert").textContent).toContain(invalid);
  const imagePanel = within(screen.getByRole("tabpanel", { name: "图片连接" }));
  expect(imagePanel.queryByRole("button", { name: "选择模型 image-fixture" })).toBeNull();
  expect(imagePanel.queryByText(/当前目录未返回模型条目/)).toBeNull();
  expect(switchTo("视频连接").getByRole("button", { name: "选择模型 video-model" })).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
});

it("keeps the same model ID valid when its two distinct provider identities differ", async () => {
  const request = setup({ ...image, sources: [
    source,
    { ...source, id: "second-provider", display_name: "Second provider", active: false, selected_model_id: "", models: [{ ...original }] },
  ] });
  await ready();
  const imagePanel = within(screen.getByRole("tabpanel", { name: "图片连接" }));
  expect(screen.queryByRole("alert")).toBeNull();
  const cards = imagePanel.getAllByRole("button", { name: "选择模型 image-fixture" });
  expect(cards).toHaveLength(2);
  expect(cards.map(card => card.getAttribute("aria-pressed"))).toEqual(["true", "false"]);
  const detailIds = cards.map(card => card.getAttribute("aria-describedby"));
  expect(new Set(detailIds).size).toBe(2);
  expect(document.getElementById(detailIds[0]!)?.textContent).toContain(source.display_name);
  expect(document.getElementById(detailIds[1]!)?.textContent).toContain("Second provider");
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
});

it("does not confirm a matching model selection receipt with duplicate identities and retains the sibling draft", async () => {
  const request = setup(initialCatalogue, true);
  await ready();
  const videoPanel = switchTo("视频连接");
  fireEvent.change(videoPanel.getByLabelText("默认模型"), { target: { value: "preserved-synthetic-draft" } });
  const imagePanel = switchTo("图片连接");
  fireEvent.click(imagePanel.getByRole("button", { name: "选择模型 " + newId }));
  await ready();
  expect(screen.queryByText("默认媒体模型已保存。")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("默认媒体模型保存结果未确认，请重新读取配置。");
  expect(screen.getByRole("alert").textContent).toContain(invalid);
  expect(imagePanel.queryByRole("button", { name: "选择模型 " + newId })).toBeNull();
  switchTo("视频连接");
  expect(videoPanel.getByLabelText<HTMLInputElement>("默认模型").value).toBe("preserved-synthetic-draft");
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "selectImageModel", "listSettings"]);
});

