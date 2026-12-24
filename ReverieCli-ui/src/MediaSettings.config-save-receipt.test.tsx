// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
type Fault = "conflict" | "missing-digest" | "clear-conflict" | "catalogue-error" | "none";
const rawModel = "  new-model\u0085";
const rawUrl = "  https://synthetic.invalid/v1  ";
const rawEnvironmentName = "  MEDIA_SYNTHETIC_ENV  ";
const unconfirmed = "媒体连接保存结果未确认，草稿已保留。请重新读取配置。";
const saved = "媒体连接已保存。";

function setup(fault: Fault, clear = false) {
  const initial = structuredClone(native.settings.settings);
  const updated = structuredClone(initial);
  let written = false;
  Object.assign(updated.media.text_to_image, clear
    ? { enabled: false, base_url: "", default_model: "", api_key_env: "", has_api_key: false }
    : { base_url: "https://synthetic.invalid/v1", default_model: "new-model", api_key_env: "MEDIA_SYNTHETIC_ENV" });
  updated.media.migration.config_digest = "new-synthetic-digest";
  if (fault === "conflict") updated.media.text_to_image.default_model = "unexpected-third-model";
  if (fault === "clear-conflict") updated.media.text_to_image.has_api_key = true;
  const response = fault === "missing-digest"
    ? { ...updated, media: { ...updated.media, migration: { required: false } } }
    : updated;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(initial) };
    if (action === "getImageModelSources") {
      if (written && fault === "catalogue-error") throw Error("Synthetic local catalogue readback unavailable");
      return structuredClone(native.images);
    }
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    if (action === "setMediaConfig") { written = true; return { type: "media.updated", settings: response, workspace: {} }; }
    throw Error("Unexpected mock action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

async function submit(fault: Fault, clear = false) {
  const request = setup(fault, clear);
  render(<MediaSettings projectRoot="C:/fixture" />);
  await waitFor(() => expect((screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled).toBe(false));
  const panel = within(screen.getByRole("tabpanel", { name: "图片连接" }));
  fireEvent.change(panel.getByLabelText("默认模型"), { target: { value: clear ? "" : rawModel } });
  fireEvent.change(panel.getByLabelText("基础 URL"), { target: { value: clear ? "" : rawUrl } });
  fireEvent.change(panel.getByLabelText("环境变量名称"), { target: { value: clear ? "" : rawEnvironmentName } });
  if (clear) {
    fireEvent.click(panel.getByRole("checkbox", { name: "启用连接" }));
    fireEvent.change(panel.getByLabelText("密钥操作"), { target: { value: "clear" } });
  }
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  await waitFor(() => expect((screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled).toBe(false));
  return { panel, request };
}

it.each(["conflict", "missing-digest"] as const)("preserves the unsaved public draft instead of claiming success on %s", async fault => {
  const { panel, request } = await submit(fault);
  expect(screen.queryByText(saved)).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(unconfirmed);
  expect((panel.getByLabelText("默认模型") as HTMLInputElement).value).toBe(rawModel);
  expect((panel.getByLabelText("基础 URL") as HTMLInputElement).value).toBe(rawUrl);
  expect((panel.getByLabelText("环境变量名称") as HTMLInputElement).value).toBe(rawEnvironmentName);
  expect((panel.getByRole("button", { name: "保存连接" }) as HTMLButtonElement).disabled).toBe(false);
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources", "setMediaConfig"]);
});

it("preserves an explicit clear operation if the kernel still reports a stored key", async () => {
  const { panel, request } = await submit("clear-conflict", true);
  expect(screen.queryByText(saved)).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(unconfirmed);
  expect((panel.getByLabelText("密钥操作") as HTMLSelectElement).value).toBe("clear");
  expect((panel.getByLabelText("默认模型") as HTMLInputElement).value).toBe("");
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources", "setMediaConfig"]);
  const patch = request.mock.calls.find(([action]) => action === "setMediaConfig")?.[1];
  expect(patch?.clearFields).toEqual(["api_key"]);
  expect(patch?.patch).not.toHaveProperty("api_key");
});

it("accepts the exact normalized public fields reported by Rust trim semantics", async () => {
  const { panel, request } = await submit("none");
  expect(screen.getByText(saved)).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  await waitFor(() => expect((panel.getByLabelText("默认模型") as HTMLInputElement).value).toBe("new-model"));
  expect((panel.getByLabelText("基础 URL") as HTMLInputElement).value).toBe("https://synthetic.invalid/v1");
  expect((panel.getByLabelText("环境变量名称") as HTMLInputElement).value).toBe("MEDIA_SYNTHETIC_ENV");
  expect((panel.getByRole("button", { name: "保存连接" }) as HTMLButtonElement).disabled).toBe(true);
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources", "setMediaConfig", "getImageModelSources"]);
});

it("accepts empty disabled connection fields and a confirmed clear without inspecting credential contents", async () => {
  const { panel, request } = await submit("none", true);
  expect(screen.getByText(saved)).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  await waitFor(() => expect((panel.getByLabelText("密钥操作") as HTMLSelectElement).value).toBe("keep"));
  expect((panel.getByLabelText("默认模型") as HTMLInputElement).value).toBe("");
  expect((panel.getByLabelText("基础 URL") as HTMLInputElement).value).toBe("");
  expect((panel.getByRole("checkbox", { name: "启用连接" }) as HTMLInputElement).checked).toBe(false);
  expect(panel.getByText(/未保存直接密钥/)).toBeTruthy();
  expect(request.mock.calls.filter(([action]) => action === "setMediaConfig")).toHaveLength(1);
});

it("keeps a genuinely confirmed save and reports a separate local catalogue readback failure", async () => {
  const { panel, request } = await submit("catalogue-error");
  expect(screen.getByText(saved)).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("Synthetic local catalogue readback unavailable");
  await waitFor(() => expect((panel.getByLabelText("默认模型") as HTMLInputElement).value).toBe("new-model"));
  expect(request.mock.calls.filter(([action]) => action === "setMediaConfig")).toHaveLength(1);
});
