// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => cleanup());
const imageState = native.images.imageModels;
const videoState = { ...structuredClone(imageState), active_model: null, sources: [] };
const imageError = "Synthetic image catalogue unavailable";
const videoError = "Synthetic video catalogue unavailable";
type Reply = Record<string, unknown>;

function setup() {
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>): Promise<Reply> => {
    if (action === "listSettings") return { type: "settings", settings: structuredClone(native.settings.settings) };
    if (action === "getImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources") return { type: "video-models", videoModels: structuredClone(videoState) };
    throw Error("Unexpected mock action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

async function waitReady() {
  await waitFor(() => expect((screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled).toBe(false));
}

it.each([
  ["getImageModelSources", "getVideoModelSources", imageError, "图片连接"],
  ["getVideoModelSources", "getImageModelSources", videoError, "视频连接"],
])("keeps reload exclusive until its sibling settles when %s fails", async (failed, pending, error, label) => {
  const request = setup();
  const get = request.getMockImplementation()!;
  let rejectRead!: (reason: Error) => void;
  let resolveSibling!: (reply: Reply) => void;
  request.mockImplementation(async (action, payload) => {
    if (action === failed) return new Promise((_, reject) => { rejectRead = reject; });
    if (action === pending) return new Promise(resolve => { resolveSibling = resolve; });
    return get(action, payload);
  });
  render(<MediaSettings projectRoot="C:/fixture" />);
  await waitFor(() => expect(request.mock.calls.some(([action]) => action === pending)).toBe(true));
  await act(async () => { rejectRead(Error(error)); });
  const pendingDisabled = (screen.getByRole("button", { name: "重新读取配置" }) as HTMLButtonElement).disabled;
  const refreshDisabled = (screen.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled;
  await act(async () => { resolveSibling(await get(pending)); });
  await waitReady();
  expect(pendingDisabled).toBe(true);
  expect(refreshDisabled).toBe(true);
  expect(screen.getByRole("alert").textContent).toContain(label);
  expect(screen.getByRole("alert").textContent).toContain(error);
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources"]);
});

it("does not present a stale directory as the current result of a failed reload, and retries only explicitly", async () => {
  const request = setup();
  const get = request.getMockImplementation()!;
  render(<MediaSettings projectRoot="C:/fixture" />);
  await waitReady();
  const modelName = "选择模型 " + imageState.sources[0].models[0].id;
  expect(await screen.findByRole("button", { name: modelName })).toBeTruthy();
  request.mockImplementation(async (action, payload) => {
    if (action === "getImageModelSources") throw Error(imageError);
    if (action === "getVideoModelSources") throw Error(videoError);
    return get(action, payload);
  });
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await waitReady();
  expect(screen.queryByRole("button", { name: modelName })).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(imageError);
  expect(screen.getByRole("alert").textContent).toContain(videoError);
  const panel = within(screen.getByRole("tabpanel", { name: "图片连接" }));
  expect(panel.queryByText(/当前目录未返回模型条目/)).toBeNull();
  expect(request.mock.calls.filter(([action]) => action === "getImageModelSources")).toHaveLength(2);
  request.mockImplementation(get);
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await waitReady();
  expect(await screen.findByRole("button", { name: modelName })).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(request.mock.calls.filter(([action]) => action === "getImageModelSources")).toHaveLength(3);
  expect(request.mock.calls.every(([action]) => ["listSettings", "getImageModelSources", "getVideoModelSources"].includes(action))).toBe(true);
});
