// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const rawUrl = "https://p04.invalid/v1?fixture=opaque-marker";
const projectedUrl = "https://p04.invalid/v1";
const repairedUrl = "https://p04.invalid/repaired/v1";
const unconfirmed = "媒体连接保存结果未确认，草稿已保留。请重新读取配置。";
const initialDigest = native.settings.settings.media.migration.config_digest;
const reads = ["listSettings", "getImageModelSources", "getVideoModelSources"];

type Fault = "none" | "url" | "presence" | "enabled";
function setup({ redacted = false, fault = "none", presence = false }: { redacted?: boolean; fault?: Fault; presence?: boolean } = {}) {
  const settings = structuredClone(native.settings.settings);
  // Data-only mock of a disabled native configuration. The raw URL has a harmless
  // reserved-domain query marker, not a token, credential or live service.
  const raw = { ...settings.media.text_to_image, enabled: false, base_url: redacted ? rawUrl : projectedUrl, has_api_key: presence };
  function project() {
    const result = structuredClone(settings);
    result.media.text_to_image = { ...raw, base_url: raw.base_url.split("?")[0] };
    Object.assign(result.media, { diagnostics: raw.base_url.includes("?") ? [{ field: "text_to_image.base_url", code: "invalid_base_url" }] : [] });
    return result;
  }
  const request = vi.fn(async (action: string, payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: project() };
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    if (action === "setMediaConfig") {
      const patch = payload?.patch;
      if (!patch || typeof patch !== "object" || Array.isArray(patch)) throw Error("Expected a synthetic patch object");
      const next = { ...raw, ...patch };
      // Model the current native patch validation order: omission preserves the
      // invalid old raw URL and causes an error; explicitly changing it can repair it.
      if (next.base_url.includes("?")) throw Error("Invalid media configuration: text_to_image.base_url (invalid_base_url)");
      if (Array.isArray(payload?.clearFields) && payload.clearFields.includes("api_key")) next.has_api_key = false;
      Object.assign(raw, next);
      settings.media.migration.config_digest = "synthetic-updated-digest";
      const response = project();
      if (fault === "url") response.media.text_to_image.base_url = "https://other.invalid/v1";
      if (fault === "presence") response.media.text_to_image.has_api_key = !response.media.text_to_image.has_api_key;
      if (fault === "enabled") response.media.text_to_image.enabled = !response.media.text_to_image.enabled;
      return { type: "media.updated", settings: response, workspace: {} };
    }
    throw Error("Unexpected mock action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<MediaSettings projectRoot="C:/fixture" />);
  return { raw, request };
}
async function ready() {
  await waitFor(() => expect(screen.queryByRole<HTMLButtonElement>("button", { name: "重新读取配置" })?.disabled).toBe(false));
}
function imagePanel() { return within(screen.getByRole("tabpanel", { name: "图片连接" })); }
function sentPatch(request: ReturnType<typeof setup>["request"]) {
  return request.mock.calls.filter(([action]) => action === "setMediaConfig").at(-1)?.[1];
}

it("never silently rewrites an unedited redacted URL while changing the model, but allows explicit URL repair", async () => {
  const { raw, request } = setup({ redacted: true });
  const dialog = await screen.findByRole("dialog", { name: "媒体配置兼容性" });
  expect(within(dialog).getByText(/invalid_base_url/)).toBeTruthy();
  await ready();
  fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
  const panel = imagePanel();
  expect(panel.getByLabelText<HTMLInputElement>("基础 URL").value).toBe(projectedUrl);
  fireEvent.change(panel.getByLabelText("默认模型"), { target: { value: "new-model-draft" } });
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  await ready();
  expect(raw.base_url).toBe(rawUrl);
  expect(sentPatch(request)).toEqual({ projectRoot: "C:/fixture", section: "text_to_image", patch: { default_model: "new-model-draft" }, expectedDigest: initialDigest });
  expect(raw.default_model).toBe(native.settings.settings.media.text_to_image.default_model);
  expect(screen.getByRole("alert").textContent).toContain("invalid_base_url");
  expect(screen.queryByText("媒体连接已保存。")).toBeNull();
  expect(panel.getByLabelText<HTMLInputElement>("默认模型").value).toBe("new-model-draft");
  fireEvent.change(panel.getByLabelText("基础 URL"), { target: { value: repairedUrl } });
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  await ready();
  expect(sentPatch(request)).toEqual({ projectRoot: "C:/fixture", section: "text_to_image", patch: { base_url: repairedUrl, default_model: "new-model-draft" }, expectedDigest: initialDigest });
  expect(raw.base_url).toBe(repairedUrl);
  expect(raw.default_model).toBe("new-model-draft");
  expect(screen.getByText("媒体连接已保存。")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "setMediaConfig", "setMediaConfig", "getImageModelSources"]);
});

it.each(["url", "presence", "enabled"] as const)("does not accept a readback unexpectedly changing an omitted public value (%s)", async fault => {
  const { request } = setup({ fault });
  await ready();
  const panel = imagePanel();
  fireEvent.change(panel.getByLabelText("默认模型"), { target: { value: "edited-model" } });
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  await ready();
  expect(sentPatch(request)?.patch).toEqual({ default_model: "edited-model" });
  expect(screen.queryByText("媒体连接已保存。")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(unconfirmed);
  expect(panel.getByLabelText<HTMLInputElement>("默认模型").value).toBe("edited-model");
  expect(panel.getByLabelText<HTMLInputElement>("基础 URL").value).toBe(projectedUrl);
  expect(panel.getByRole<HTMLButtonElement>("button", { name: "保存连接" }).disabled).toBe(false);
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "setMediaConfig"]);
});

it("uses an empty public patch only for an explicitly requested direct-key clear, preserving all other public fields", async () => {
  const { request } = setup({ presence: true });
  await ready();
  const panel = imagePanel();
  fireEvent.change(panel.getByLabelText("密钥操作"), { target: { value: "clear" } });
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  await ready();
  expect(sentPatch(request)).toEqual({ projectRoot: "C:/fixture", section: "text_to_image", patch: {}, clearFields: ["api_key"], expectedDigest: initialDigest });
  expect(screen.getByText("媒体连接已保存。")).toBeTruthy();
  expect(panel.getByText(/未保存直接密钥/)).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "setMediaConfig", "getImageModelSources"]);
});

