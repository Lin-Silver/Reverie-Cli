// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";
import { I18nProvider } from "./i18n";

afterEach(() => cleanup());
const hint = "当前请求格式不受此连接支持。请选择支持的格式后再保存。";
const reads = ["listSettings", "getImageModelSources", "getVideoModelSources"];

function setup(section: "text_to_image" | "text_to_video", format: string, diagnostic = false) {
  const settings = structuredClone(native.settings.settings);
  Object.assign(settings.media[section], { enabled: false, api_format: format });
  if (diagnostic) {
    // Matches native migrate_legacy_media's public projection for a stored Agnes image configuration.
    Object.assign(settings.media, { diagnostics: [{ field: "text_to_image.api_format", code: "unsupported_image_api_format" }] });
  }
  const request = vi.fn(async (action: string, payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(settings) };
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    if (action === "setMediaConfig") {
      Object.assign(settings.media[section], payload?.patch);
      settings.media.migration.config_digest = "corrected-synthetic-digest";
      Object.assign(settings.media, { diagnostics: [] });
      return { type: "media.updated", settings: structuredClone(settings), workspace: {} };
    }
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

it("faithfully exposes native disabled Agnes image format, keeps its diagnostic, and requires an explicit supported correction", async () => {
  const request = setup("text_to_image", "agnes", true);
  render(<MediaSettings projectRoot="C:/fixture" />);
  const dialog = await screen.findByRole("dialog", { name: "媒体配置兼容性" });
  expect(within(dialog).getByText(/unsupported_image_api_format/)).toBeTruthy();
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
  fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
  const image = within(screen.getByRole("tabpanel", { name: "图片连接" }));
  const format = image.getByLabelText<HTMLSelectElement>("请求格式");
  expect(format.value).toBe("agnes");
  expect(format.selectedOptions[0].textContent).toContain("不支持 (agnes)");
  expect(format.selectedOptions[0].disabled).toBe(true);
  expect(image.getByText(hint)).toBeTruthy();
  expect(within(format).getByRole<HTMLOptionElement>("option", { name: "OpenAI compatible" }).disabled).toBe(false);
  expect(image.getByRole<HTMLButtonElement>("button", { name: "刷新目录" }).disabled).toBe(true);
  expect(image.getByRole<HTMLButtonElement>("button", { name: "选择模型 image-fixture" }).disabled).toBe(true);
  fireEvent.change(image.getByLabelText("默认模型"), { target: { value: "keep-public-draft" } });
  const save = image.getByRole<HTMLButtonElement>("button", { name: "保存连接" });
  expect(save.disabled).toBe(true);
  fireEvent.submit(save.closest("form")!);
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
  fireEvent.change(format, { target: { value: "openai" } });
  expect(format.value).toBe("openai");
  expect(image.queryByText(hint)).toBeNull();
  expect(save.disabled).toBe(false);
  fireEvent.click(save);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
  expect(screen.getByText("媒体连接已保存。")).toBeTruthy();
  expect((image.getByLabelText("默认模型") as HTMLInputElement).value).toBe("keep-public-draft");
  expect(save.disabled).toBe(true);
  expect(request).toHaveBeenCalledWith("setMediaConfig", expect.objectContaining({
    section: "text_to_image", patch: { api_format: "openai", default_model: "keep-public-draft" },
  }));
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "setMediaConfig", "getImageModelSources"]);
});

it("does not silently substitute an unknown future request format in the video connection, even in English", async () => {
  const request = setup("text_to_video", "future-format");
  render(<I18nProvider language="en-US"><MediaSettings projectRoot="C:/fixture" /></I18nProvider>);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "Reload configuration" }).disabled).toBe(false));
  fireEvent.click(screen.getByRole("tab", { name: "Video connection" }));
  const video = within(screen.getByRole("tabpanel", { name: "Video connection" }));
  const format = video.getByLabelText<HTMLSelectElement>("Request format");
  expect(format.value).toBe("future-format");
  expect(format.selectedOptions[0].textContent).toBe("Unsupported (future-format)");
  expect(format.selectedOptions[0].disabled).toBe(true);
  expect(video.getByText("The current request format is not supported by this connection. Choose a supported format before saving.")).toBeTruthy();
  expect(video.getByRole<HTMLButtonElement>("button", { name: "Refresh catalog" }).disabled).toBe(true);
  expect(within(format).getByRole<HTMLOptionElement>("option", { name: "Agnes" }).disabled).toBe(false);
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
});

it("keeps the existing supported Agnes video format and controls unchanged", async () => {
  const request = setup("text_to_video", "agnes");
  render(<MediaSettings projectRoot="C:/fixture" />);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
  fireEvent.click(screen.getByRole("tab", { name: "视频连接" }));
  const video = within(screen.getByRole("tabpanel", { name: "视频连接" }));
  expect(video.getByLabelText<HTMLSelectElement>("请求格式").value).toBe("agnes");
  expect(video.queryByText(hint)).toBeNull();
  expect(video.getByRole<HTMLButtonElement>("button", { name: "刷新目录" }).disabled).toBe(false);
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
});

