// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const image = native.images.imageModels;
const source = image.sources[0];
const fixtureModel = source.models[0];
const newModel = { ...fixtureModel, id: "refreshed-model", display_name: "refreshed-model" };
const refreshed = { ...image, sources: [{ ...source, models: [fixtureModel, newModel] }] };
const videoModel = { ...fixtureModel, id: "video-model", display_name: "video-model" };
const video = { active_source: "openai", active_model: null, sources: [{ ...source, selected_model_id: "", models: [videoModel] }] };
const inconsistent = "媒体模型目录与当前连接不一致，请重新读取配置。";
const reads = ["listSettings", "getImageModelSources", "getVideoModelSources"];
type Fault = "default-changed" | "url-changed" | "selected-row" | "read-error" | "raw-error-plus-change" | "valid";

function setup(fault: Fault) {
  const initial = structuredClone(native.settings.settings);
  const current = structuredClone(initial);
  current.media.migration.config_digest = "new-synthetic-readback";
  if (fault === "default-changed" || fault === "raw-error-plus-change") current.media.text_to_image.default_model = "independent-image";
  if (fault === "url-changed") current.media.text_to_image.base_url = "https://independent.invalid/v1";
  let sent = false;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") {
      if (sent && fault === "read-error") throw Error("Synthetic settings readback unavailable");
      return { type: "settings", settings: structuredClone(sent ? current : initial) };
    }
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: structuredClone(video) };
    if (action === "refreshImageModelSources") {
      sent = true;
      const result = structuredClone(refreshed);
      if (fault === "selected-row") result.sources[0].selected_model_id = newModel.id;
      return { type: "image-models", imageModels: result, ...(fault === "raw-error-plus-change" ? { catalog_error: "Synthetic HTTP 503" } : {}) };
    }
    throw Error("Unexpected mock action " + action);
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

it.each(["default-changed", "url-changed", "selected-row", "read-error", "raw-error-plus-change"] as const)("does not publish a refreshed catalogue that cannot be bound to current settings (%s)", async fault => {
  const request = setup(fault);
  await ready();
  const videoPanel = switchTo("视频连接");
  fireEvent.change(videoPanel.getByLabelText("默认模型"), { target: { value: "retained-video-draft" } });
  const imagePanel = switchTo("图片连接");
  expect(imagePanel.getByRole("button", { name: "选择模型 image-fixture" })).toBeTruthy();
  fireEvent.click(imagePanel.getByRole("button", { name: "刷新目录" }));
  await ready();
  expect(screen.getByRole("alert").textContent).toContain(fault === "read-error" ? "Synthetic settings readback unavailable" : inconsistent);
  if (fault === "raw-error-plus-change") expect(screen.getByRole("alert").textContent).toContain("Synthetic HTTP 503");
  expect(imagePanel.queryByRole("button", { name: "选择模型 image-fixture" })).toBeNull();
  expect(imagePanel.queryByRole("button", { name: "选择模型 refreshed-model" })).toBeNull();
  expect(imagePanel.queryByText(/当前目录未返回模型条目/)).toBeNull();
  await waitFor(() => {
    expect(imagePanel.getByLabelText<HTMLInputElement>("默认模型").value).toBe(
      fault === "default-changed" || fault === "raw-error-plus-change" ? "independent-image" : "image-fixture",
    );
    expect(imagePanel.getByLabelText<HTMLInputElement>("基础 URL").value).toBe(
      fault === "url-changed" ? "https://independent.invalid/v1" : native.settings.settings.media.text_to_image.base_url,
    );
  });
  switchTo("视频连接");
  expect(videoPanel.getByLabelText<HTMLInputElement>("默认模型").value).toBe("retained-video-draft");
  expect(videoPanel.getByRole("button", { name: "选择模型 video-model" })).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "refreshImageModelSources", "listSettings"]);
});

it("publishes a genuinely matching refreshed catalogue after the paired settings read without extra requests", async () => {
  const request = setup("valid");
  await ready();
  const panel = switchTo("图片连接");
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  await ready();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(panel.getByRole("button", { name: "选择模型 image-fixture" }).getAttribute("aria-pressed")).toBe("true");
  expect(panel.getByRole("button", { name: "选择模型 refreshed-model" }).getAttribute("aria-pressed")).toBe("false");
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "refreshImageModelSources", "listSettings"]);
});

