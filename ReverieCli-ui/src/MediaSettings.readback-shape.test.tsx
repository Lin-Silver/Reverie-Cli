// @vitest-environment jsdom
import { Component, type ReactNode } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const valid = native.settings.settings;
const media = valid.media;
const malformed = "媒体配置读取结果不完整，请重新读取配置。";
const unavailable = "当前内核未提供媒体配置接口。";

class PanelBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() { return this.state.failed ? <div data-testid="panel-crashed">Synthetic renderer boundary</div> : this.props.children; }
}

function setup(...settings: unknown[]) {
  let reads = 0;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(settings[reads++] ?? valid) };
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    if (action === "selectImageModel") return { type: "image-model.selected", selected: native.images.imageModels.active_model, imageModels: native.images.imageModels };
    throw Error("Unexpected mock action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

function open() { render(<PanelBoundary><MediaSettings projectRoot="C:/fixture" /></PanelBoundary>); }
async function settle() {
  await waitFor(() => { const retry = screen.queryByRole<HTMLButtonElement>("button", { name: "重新读取配置" }); expect(screen.queryByTestId("panel-crashed") || (retry && !retry.disabled)).toBeTruthy(); });
}
async function finishRetry() {
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await waitFor(() => expect((screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled).toBe(false));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(await screen.findByRole("button", { name: "保存连接" })).toBeTruthy();
}

it.each([
  ["missing video connection", { ...media, text_to_video: undefined }],
  ["missing diagnostics", { ...media, diagnostics: undefined }],
  ["missing migration", { ...media, migration: undefined }],
  ["missing digest", { ...media, migration: { required: false } }],
  ["invalid diagnostics", { ...media, diagnostics: "not-the-diagnostics-array" }],
  ["nonobject media", false],
])("rejects %s before rendering, and offers an explicit clean retry", async (_name, invalid) => {
  const request = setup({ ...valid, media: invalid }, valid);
  open();
  await settle();
  expect(screen.queryByTestId("panel-crashed")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(malformed);
  expect(screen.queryByRole("button", { name: "保存连接" })).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings"]);
  await finishRetry();
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "listSettings", "getImageModelSources", "getVideoModelSources"]);
});

it.each([{ ...valid, media: undefined }, { ...valid, media: null }])("retains the existing unsupported-older-kernel message and retries only explicitly", async settings => {
  const request = setup(settings, valid);
  open();
  await settle();
  expect(screen.queryByTestId("panel-crashed")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(unavailable);
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings"]);
  await finishRetry();
});

it("keeps a last valid configuration and unsaved public draft if a new read has an incomplete digest", async () => {
  const request = setup(valid, { ...valid, media: { ...media, migration: { required: false } } });
  open();
  await waitFor(() => expect((screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled).toBe(false));
  const panel = within(screen.getByRole("tabpanel", { name: "图片连接" }));
  fireEvent.change(panel.getByLabelText("默认模型"), { target: { value: "draft-not-submitted" } });
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await settle();
  expect(screen.queryByTestId("panel-crashed")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(malformed);
  expect((panel.getByLabelText("默认模型") as HTMLInputElement).value).toBe("draft-not-submitted");
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources", "listSettings"]);
});

it("keeps an exact model receipt from reporting current success if its subsequent settings readback is malformed", async () => {
  const request = setup(valid, { ...valid, media: { ...media, text_to_video: undefined } });
  open();
  const id = native.images.imageModels.active_model.id;
  const card = await screen.findByRole("button", { name: "选择模型 " + id });
  await waitFor(() => expect((card as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(card);
  await settle();
  expect(screen.queryByTestId("panel-crashed")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(malformed);
  expect(screen.queryByText("默认媒体模型已保存。")).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources", "selectImageModel", "listSettings"]);
});
