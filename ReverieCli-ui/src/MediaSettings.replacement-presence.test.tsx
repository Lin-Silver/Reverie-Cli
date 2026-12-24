// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const dummy = "synthetic-placeholder-only";
const unconfirmed = "媒体连接保存结果未确认，草稿已保留。请重新读取配置。";
const blankHint = "替换密钥时不能只输入空白字符。";
const reads = ["listSettings", "getImageModelSources", "getVideoModelSources"];

function setup(publicPresence: boolean) {
  const initial = structuredClone(native.settings.settings);
  Object.assign(initial.media.text_to_image, { enabled: false, has_api_key: false });
  const updated = structuredClone(initial);
  updated.media.text_to_image.has_api_key = publicPresence;
  updated.media.migration.config_digest = "synthetic-receipt-digest";
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(initial) };
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    if (action === "setMediaConfig") return { type: "media.updated", settings: structuredClone(updated), workspace: {} };
    throw Error("Unexpected mock action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}
async function ready() {
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
}
async function open(publicPresence: boolean) {
  const request = setup(publicPresence);
  render(<MediaSettings projectRoot="C:/fixture" />);
  await ready();
  const panel = within(screen.getByRole("tabpanel", { name: "图片连接" }));
  fireEvent.change(panel.getByLabelText("密钥操作"), { target: { value: "replace" } });
  const input = panel.getByLabelText<HTMLInputElement>("新 API 密钥");
  const save = panel.getByRole<HTMLButtonElement>("button", { name: "保存连接" });
  expect(input.type).toBe("password");
  return { panel, input, save, request };
}

it("does not report a successful replacement when the returned public presence is false, and retains only the synthetic unsaved draft", async () => {
  const { panel, input, save, request } = await open(false);
  fireEvent.change(input, { target: { value: dummy } });
  fireEvent.click(save);
  await ready();
  expect(screen.queryByText("媒体连接已保存。")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(unconfirmed);
  expect(panel.getByLabelText<HTMLInputElement>("新 API 密钥").value).toBe(dummy);
  expect(panel.getByLabelText<HTMLSelectElement>("密钥操作").value).toBe("replace");
  expect(save.disabled).toBe(false);
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "setMediaConfig"]);
});

it("accepts a matching replacement receipt with public presence true without ever reading the stored credential", async () => {
  const { panel, input, save, request } = await open(true);
  fireEvent.change(input, { target: { value: dummy } });
  fireEvent.click(save);
  await ready();
  expect(screen.getByText("媒体连接已保存。")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(panel.queryByLabelText("新 API 密钥")).toBeNull();
  expect(panel.getByLabelText<HTMLSelectElement>("密钥操作").value).toBe("keep");
  expect(panel.getByText(/已保存密钥，内容不回显。/)).toBeTruthy();
  expect(save.disabled).toBe(true);
  expect(request.mock.calls.map(([action]) => action)).toEqual([...reads, "setMediaConfig", "getImageModelSources"]);
});

it.each(["   ", "\u0085\u3000"])("does not send a whitespace-only synthetic replacement via button or direct form submit (%s)", async blank => {
  const { panel, input, save, request } = await open(false);
  fireEvent.change(input, { target: { value: blank } });
  expect(save.disabled).toBe(true);
  expect(panel.getByText(blankHint)).toBeTruthy();
  fireEvent.click(save);
  fireEvent.submit(save.closest("form")!);
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
  fireEvent.change(input, { target: { value: dummy } });
  expect(panel.queryByText(blankHint)).toBeNull();
  expect(save.disabled).toBe(false);
  expect(request.mock.calls.map(([action]) => action)).toEqual(reads);
});

