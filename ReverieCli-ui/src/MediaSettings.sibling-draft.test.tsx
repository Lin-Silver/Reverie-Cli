// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());

type Readback = "reordered" | "changed" | "key-presence-changed";
function setup(readback: Readback) {
  let current = structuredClone(native.settings.settings);
  const initial = structuredClone(current);
  const request = vi.fn(async (action: string, payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(current) };
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    if (action === "setMediaConfig") {
      const section = payload?.section as "text_to_image" | "text_to_video";
      const patch = payload?.patch as Record<string, unknown>;
      // The mock writes only public fields; no credentials are read or sent to a real provider.
      const { api_key: _synthetic, ...fields } = patch;
      Object.assign(current.media[section], fields);
      // Model the native public presence receipt, not stored credential contents.
      if (typeof _synthetic === "string" && _synthetic.length > 0) current.media[section].has_api_key = true;
      current.media.migration.config_digest = section === "text_to_image" ? "image-saved-digest" : "video-saved-digest";
      if (section === "text_to_image") {
        const video = current.media.text_to_video;
        current.media.text_to_video = {
          has_api_key: readback === "key-presence-changed" ? true : video.has_api_key,
          enabled: video.enabled, default_model: video.default_model,
          base_url: readback === "changed" ? "https://new-public.invalid/v1" : video.base_url,
          api_key_env: video.api_key_env, api_format: video.api_format,
        };
      }
      return { type: "media.updated", settings: structuredClone(current), workspace: {} };
    }
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return { request, initial };
}
function panel(name: "图片连接" | "视频连接") {
  return within(screen.getByRole("tabpanel", { name }));
}
function switchTo(name: "图片连接" | "视频连接") {
  fireEvent.click(screen.getByRole("tab", { name }));
  return panel(name);
}
async function ready() {
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
}

it("preserves the sibling draft and synthetic replacement input when only response key order changes, then saves using the latest digest only on request", async () => {
  const { request } = setup("reordered");
  render(<MediaSettings projectRoot="C:/fixture" />);
  await ready();
  const video = switchTo("视频连接");
  fireEvent.change(video.getByLabelText("默认模型"), { target: { value: "video-draft" } });
  fireEvent.change(video.getByLabelText("密钥操作"), { target: { value: "replace" } });
  fireEvent.change(video.getByLabelText("新 API 密钥"), { target: { value: "synthetic-not-real" } });
  const image = switchTo("图片连接");
  fireEvent.change(image.getByLabelText("默认模型"), { target: { value: "image-saved" } });
  fireEvent.click(image.getByRole("button", { name: "保存连接" }));
  await ready();
  expect((image.getByLabelText("默认模型") as HTMLInputElement).value).toBe("image-saved");
  expect((image.getByRole("button", { name: "保存连接" }) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByText("媒体连接已保存。")).toBeTruthy();
  switchTo("视频连接");
  expect((video.getByLabelText("默认模型") as HTMLInputElement).value).toBe("video-draft");
  expect((video.getByLabelText("密钥操作") as HTMLSelectElement).value).toBe("replace");
  expect((video.getByLabelText("新 API 密钥") as HTMLInputElement).value).toBe("synthetic-not-real");
  expect(video.queryByText("存在冲突")).toBeNull();
  expect(request.mock.calls.filter(([action]) => action === "setMediaConfig")).toHaveLength(1);
  fireEvent.click(video.getByRole("button", { name: "保存连接" }));
  await ready();
  expect(request.mock.calls.filter(([action]) => action === "setMediaConfig")).toHaveLength(2);
  expect(request).toHaveBeenLastCalledWith("getVideoModelSources", { projectRoot: "C:/fixture" });
  expect(request).toHaveBeenCalledWith("setMediaConfig", expect.objectContaining({
    section: "text_to_video", expectedDigest: "image-saved-digest",
    patch: expect.objectContaining({ default_model: "video-draft", api_key: "synthetic-not-real" }),
  }));
  expect(video.queryByLabelText("新 API 密钥")).toBeNull();
  expect(video.getByText(/已保存密钥，内容不回显。/)).toBeTruthy();
  expect((video.getByRole("button", { name: "保存连接" }) as HTMLButtonElement).disabled).toBe(true);
});

it.each(["changed", "key-presence-changed"] as const)("retains the draft but does not overwrite a genuinely changed sibling connection (%s) before explicit reload", async readback => {
  const { request, initial } = setup(readback);
  render(<MediaSettings projectRoot="C:/fixture" />);
  await ready();
  const video = switchTo("视频连接");
  fireEvent.change(video.getByLabelText("默认模型"), { target: { value: "keep-this-draft" } });
  fireEvent.change(video.getByLabelText("密钥操作"), { target: { value: "clear" } });
  const image = switchTo("图片连接");
  fireEvent.change(image.getByLabelText("默认模型"), { target: { value: "image-saved" } });
  fireEvent.click(image.getByRole("button", { name: "保存连接" }));
  await ready();
  switchTo("视频连接");
  expect((video.getByLabelText("默认模型") as HTMLInputElement).value).toBe("keep-this-draft");
  expect((video.getByLabelText("密钥操作") as HTMLSelectElement).value).toBe("clear");
  expect(video.getByText(/存在冲突/).getAttribute("role")).toBe("status");
  expect(video.getByText("视频连接: 已禁用").getAttribute("role")).toBe("status");
  const save = video.getByRole<HTMLButtonElement>("button", { name: "保存连接" });
  expect(save.disabled).toBe(true);
  expect(video.getByRole<HTMLButtonElement>("button", { name: "刷新目录" }).disabled).toBe(true);
  fireEvent.submit(save.closest("form")!);
  expect(request.mock.calls.filter(([action]) => action === "setMediaConfig")).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await ready();
  const reloaded = panel("视频连接");
  expect((reloaded.getByLabelText("默认模型") as HTMLInputElement).value).toBe(initial.media.text_to_video.default_model);
  expect((reloaded.getByLabelText("基础 URL") as HTMLInputElement).value).toBe(readback === "changed" ? "https://new-public.invalid/v1" : initial.media.text_to_video.base_url);
  expect((reloaded.getByLabelText("密钥操作") as HTMLSelectElement).value).toBe("keep");
  expect(reloaded.queryByText(/存在冲突/)).toBeNull();
  expect(reloaded.getByText("视频连接: 已禁用").getAttribute("role")).toBe("status");
  expect(request.mock.calls.filter(([action]) => action === "setMediaConfig")).toHaveLength(1);
});

it("adopts a genuinely changed sibling configuration when that tab has no draft", async () => {
  setup("changed");
  render(<MediaSettings projectRoot="C:/fixture" />);
  await ready();
  const image = panel("图片连接");
  fireEvent.change(image.getByLabelText("默认模型"), { target: { value: "image-saved" } });
  fireEvent.click(image.getByRole("button", { name: "保存连接" }));
  await ready();
  const video = switchTo("视频连接");
  expect((video.getByLabelText("基础 URL") as HTMLInputElement).value).toBe("https://new-public.invalid/v1");
  expect(video.queryByText(/存在冲突/)).toBeNull();
  expect(video.getByText("视频连接: 已禁用").getAttribute("role")).toBe("status");
  expect(video.getByRole<HTMLButtonElement>("button", { name: "保存连接" }).disabled).toBe(true);
});

