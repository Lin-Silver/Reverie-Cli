// @vitest-environment jsdom
import { Component, type ReactNode } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const image = native.images.imageModels;
const base = image.sources[0];
const newId = "new-model";
const extraModel = { ...base.models[0], id: newId, display_name: newId };
const catalogue = { ...image, sources: [{ ...base, models: [...base.models, extraModel] }] };
const videoModel = { ...base.models[0], id: "video-model", display_name: "video-model" };
const video = { active_source: "openai", active_model: null, sources: [{ ...base, selected_model_id: "", models: [videoModel] }] };
const invalid = "媒体模型目录读取结果不完整，请重新读取配置。";

class Boundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() { return this.state.failed ? <div data-testid="boundary">Synthetic boundary</div> : this.props.children; }
}

function setup(fault: "initial" | "save" | "refresh" | "select", bad?: unknown) {
  const settings = structuredClone(native.settings.settings);
  let saved = false;
  const request = vi.fn(async (action: string, payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(settings) };
    if (action === "getImageModelSources") {
      if (fault === "initial" || saved && fault === "save") return { type: "image-models", imageModels: structuredClone(bad) };
      return { type: "image-models", imageModels: structuredClone(catalogue) };
    }
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: structuredClone(video) };
    if (action === "setMediaConfig" && fault === "save") {
      Object.assign(settings.media.text_to_image, payload?.patch);
      settings.media.migration.config_digest = "saved-synthetic-digest";
      saved = true;
      return { type: "media.updated", settings: structuredClone(settings), workspace: {} };
    }
    if (action === "refreshImageModelSources" && fault === "refresh") return { type: "image-models", imageModels: structuredClone(bad), catalog_error: "Synthetic upstream HTTP 503" };
    if (action === "selectImageModel" && fault === "select") {
      const active = { ...image.active_model, id: newId, display_name: newId };
      settings.media.text_to_image.default_model = newId;
      settings.media.migration.config_digest = "selected-synthetic-digest";
      return { type: "image-model.selected", selected: active, imageModels: { ...catalogue, active_model: active, sources: [{ ...base, selected_model_id: newId, models: [...base.models, extraModel] }, null] } };
    }
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<Boundary><MediaSettings projectRoot="C:/fixture" /></Boundary>);
  return request;
}
async function settled() {
  await waitFor(() => expect(screen.queryByTestId("boundary") || (screen.queryByRole<HTMLButtonElement>("button", { name: "重新读取配置" })?.disabled === false)).toBeTruthy());
}
function panel(name: "图片连接" | "视频连接") { return within(screen.getByRole("tabpanel", { name })); }
function switchTo(name: "图片连接" | "视频连接") { fireEvent.click(screen.getByRole("tab", { name })); return panel(name); }
const reads = ["listSettings", "getImageModelSources", "getVideoModelSources"];

it.each([
  ["omitted payload", undefined],
  ["missing sources", { active_source: "openai", active_model: null }],
  ["not array", { ...image, sources: "invalid" }],
  ["null source", { ...image, sources: [null] }],
  ["null model", { ...image, sources: [{ ...base, models: [null] }] }],
  ["object display name", { ...image, sources: [{ ...base, models: [{ ...base.models[0], display_name: { text: "invalid" } }] }] }],
])("keeps the panel and valid sibling directory on malformed %s", async (_name, bad) => {
  const request = setup("initial", bad);
  await settled();
  expect(screen.queryByTestId("boundary")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("图片连接");
  expect(screen.getByRole("alert").textContent).toContain(invalid);
  expect(panel("图片连接").queryByText(/当前目录未返回模型条目/)).toBeNull();
  expect(switchTo("视频连接").getByRole("button", { name: "选择模型 video-model" })).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
});

it("does not crash or discard the unsaved sibling draft when catalogue readback is malformed after a verified save", async () => {
  const request = setup("save", { ...image, sources: [{ ...base, models: [null] }] });
  await settled();
  const video = switchTo("视频连接");
  fireEvent.change(video.getByLabelText("默认模型"), { target: { value: "keep-video-draft" } });
  const imagePanel = switchTo("图片连接");
  fireEvent.change(imagePanel.getByLabelText("默认模型"), { target: { value: "confirmed-image" } });
  fireEvent.click(imagePanel.getByRole("button", { name: "保存连接" }));
  await settled();
  expect(screen.queryByTestId("boundary")).toBeNull();
  expect(screen.getByText("媒体连接已保存。")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("配置已提交，但重新读取目录失败：");
  expect(screen.getByRole("alert").textContent).toContain(invalid);
  expect((imagePanel.getByLabelText("默认模型") as HTMLInputElement).value).toBe("confirmed-image");
  expect(imagePanel.queryByText(/当前目录未返回模型条目/)).toBeNull();
  switchTo("视频连接");
  expect((video.getByLabelText("默认模型") as HTMLInputElement).value).toBe("keep-video-draft");
  expect(video.getByRole("button", { name: "选择模型 video-model" })).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "setMediaConfig", "getImageModelSources"]);
});

it("shows malformed explicit refresh as unavailable alongside its actual error, not as an empty or stale current catalogue", async () => {
  const request = setup("refresh", { ...image, sources: [null] });
  await settled();
  const imagePanel = panel("图片连接");
  expect(imagePanel.getByRole("button", { name: "选择模型 image-fixture" })).toBeTruthy();
  fireEvent.click(imagePanel.getByRole("button", { name: "刷新目录" }));
  await settled();
  expect(screen.queryByTestId("boundary")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("Synthetic upstream HTTP 503");
  expect(screen.getByRole("alert").textContent).toContain(invalid);
  expect(imagePanel.queryByRole("button", { name: "选择模型 image-fixture" })).toBeNull();
  expect(imagePanel.queryByText(/当前目录未返回模型条目/)).toBeNull();
  expect(switchTo("视频连接").getByRole("button", { name: "选择模型 video-model" })).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "refreshImageModelSources", "listSettings"]);
});

it("does not report a selection success or crash on another malformed source in the same otherwise matching receipt", async () => {
  const request = setup("select");
  await settled();
  const video = switchTo("视频连接");
  fireEvent.change(video.getByLabelText("默认模型"), { target: { value: "keep-video-draft" } });
  const imagePanel = switchTo("图片连接");
  fireEvent.click(imagePanel.getByRole("button", { name: "选择模型 " + newId }));
  await settled();
  expect(screen.queryByTestId("boundary")).toBeNull();
  expect(screen.queryByText("默认媒体模型已保存。")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("默认媒体模型保存结果未确认，请重新读取配置。");
  expect(screen.getByRole("alert").textContent).toContain(invalid);
  expect(imagePanel.queryByRole("button", { name: "选择模型 " + newId })).toBeNull();
  switchTo("视频连接");
  expect((video.getByLabelText("默认模型") as HTMLInputElement).value).toBe("keep-video-draft");
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "selectImageModel", "listSettings"]);
});

