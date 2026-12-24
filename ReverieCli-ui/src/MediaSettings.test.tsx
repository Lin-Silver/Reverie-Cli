// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";

afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

function install(settings: Record<string, unknown> = structuredClone(native.settings.settings)) {
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>): Promise<Record<string, unknown>> => {
    if (action === "listSettings") return { type: "settings", settings };
    if (action === "getImageModelSources" || action === "refreshImageModelSources") return structuredClone(native.images);
    if (action === "getVideoModelSources" || action === "refreshVideoModelSources") return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
    if (action === "setMediaConfig" || action === "migrateMediaConfig") return { type: "media.updated", settings, workspace: {} };
    if (action === "selectImageModel") return { type: "image-model.selected", imageModels: native.images.imageModels, selected: native.images.imageModels.active_model };
    throw Error("Unexpected action " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

async function imagePanel() {
  await screen.findByRole("button", { name: "保存连接" });
  return within(screen.getByRole("tabpanel", { name: "图片连接" }));
}

it("reads scope defaults locally, keeps stored secrets absent and does not automatically fetch a directory", async () => {
  const request = install(); render(<MediaSettings projectRoot="C:/fixture" />);
  const panel = await imagePanel();
  expect((panel.getByLabelText("基础 URL") as HTMLInputElement).value).toBe(native.settings.settings.media.text_to_image.base_url);
  expect(panel.getByText(/已保存密钥，内容不回显。/)).toBeTruthy();
  expect(panel.queryByLabelText("新 API 密钥")).toBeNull();
  expect(request).toHaveBeenCalledWith("listSettings", { projectRoot: "C:/fixture" });
  expect(request).toHaveBeenCalledWith("getImageModelSources", { projectRoot: "C:/fixture" });
  expect(request).not.toHaveBeenCalledWith("refreshImageModelSources", expect.anything());
  expect(request).not.toHaveBeenCalledWith("setMediaConfig", expect.anything());
});

it("saves the inspected scope/digest and omitted secret without attaching a conversation identity", async () => {
  const request = install(); render(<MediaSettings projectRoot="C:/fixture" />);
  const panel = await imagePanel();
  fireEvent.change(panel.getByLabelText("默认模型"), { target: { value: "new-image" } });
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  await waitFor(() => expect(request).toHaveBeenCalledWith("setMediaConfig", expect.objectContaining({ projectRoot: "C:/fixture", section: "text_to_image", expectedDigest: native.settings.settings.media.migration.config_digest, patch: expect.objectContaining({ default_model: "new-image" }) })));
  const payload = request.mock.calls.find(call => call[0] === "setMediaConfig")?.[1] as Record<string, unknown>;
  expect(payload).not.toHaveProperty("sessionId");
  expect(payload.patch).not.toHaveProperty("api_key");
  expect(payload).not.toHaveProperty("clearFields");
});

it("masks replacement input and preserves the exact draft and error when native CAS rejects saving", async () => {
  const request = install(); const original = request.getMockImplementation()!;
  request.mockImplementation(async action => { if (action === "setMediaConfig") throw Error("Media configuration changed; inspect it again."); return original(action); });
  render(<MediaSettings projectRoot="C:/fixture" />); const panel = await imagePanel();
  fireEvent.change(panel.getByLabelText("密钥操作"), { target: { value: "replace" } });
  const secret = panel.getByLabelText("新 API 密钥") as HTMLInputElement;
  fireEvent.change(secret, { target: { value: "synthetic-private-value" } });
  expect(secret.type).toBe("password");
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  expect(await screen.findByRole("alert")).toHaveProperty("textContent", "Media configuration changed; inspect it again.");
  expect(secret.value).toBe("synthetic-private-value");
  expect(request.mock.calls.filter(call => call[0] === "setMediaConfig")).toHaveLength(1);
  expect(request.mock.calls.filter(call => call[0] === "listSettings")).toHaveLength(1);
});

it("clears a stored key only through the explicit native clearFields path", async () => {
  const request = install(); render(<MediaSettings projectRoot="C:/fixture" />); const panel = await imagePanel();
  fireEvent.change(panel.getByLabelText("密钥操作"), { target: { value: "clear" } });
  fireEvent.click(panel.getByRole("button", { name: "保存连接" }));
  await waitFor(() => expect(request).toHaveBeenCalledWith("setMediaConfig", expect.objectContaining({ clearFields: ["api_key"] })));
  const payload = request.mock.calls.find(call => call[0] === "setMediaConfig")?.[1] as { patch: object };
  expect(payload.patch).not.toHaveProperty("api_key");
});

it("keeps image format OpenAI and edits the separate video connection as Agnes", async () => {
  const request = install(); render(<MediaSettings projectRoot="C:/fixture" />); const image = await imagePanel();
  expect(within(image.getByLabelText("请求格式")).queryByRole("option", { name: "Agnes" })).toBeNull();
  fireEvent.click(screen.getByRole("tab", { name: "视频连接" }));
  const video = within(screen.getByRole("tabpanel", { name: "视频连接" }));
  fireEvent.change(video.getByLabelText("请求格式"), { target: { value: "agnes" } });
  fireEvent.click(video.getByRole("button", { name: "保存连接" }));
  await waitFor(() => expect(request).toHaveBeenCalledWith("setMediaConfig", expect.objectContaining({ section: "text_to_video", patch: expect.objectContaining({ api_format: "agnes" }) })));
});

it("shows a native catalogue error and retries only after another explicit refresh", async () => {
  const request = install(); const original = request.getMockImplementation()!;
  request.mockImplementation(async action => action === "refreshImageModelSources" ? { ...native.images, catalog_error: "Media directory HTTP 503" } : original(action));
  render(<MediaSettings projectRoot="C:/fixture" />); const panel = await imagePanel();
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  expect(await screen.findByRole("alert")).toHaveProperty("textContent", "Media directory HTTP 503");
  await waitFor(() => expect((panel.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled).toBe(false));
  expect(request.mock.calls.filter(call => call[0] === "refreshImageModelSources")).toHaveLength(1);
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  await waitFor(() => expect(request.mock.calls.filter(call => call[0] === "refreshImageModelSources")).toHaveLength(2));
});

it("selects the actual catalogue model with the current inspected digest", async () => {
  const request = install(); render(<MediaSettings projectRoot="C:/fixture" />); const panel = await imagePanel();
  const id = native.images.imageModels.sources[0].models[0].id;
  fireEvent.click(panel.getByRole("button", { name: "选择模型 " + id }));
  await waitFor(() => expect(request).toHaveBeenCalledWith("selectImageModel", { projectRoot: "C:/fixture", source: "openai", modelId: id, expectedDigest: native.settings.settings.media.migration.config_digest }));
});

it("shows complete real incompatible migration diagnostics in a dismissible message box without retrying", async () => {
  const request = install(structuredClone(native.incompatible.settings));
  render(<MediaSettings projectRoot="C:/fixture" />);
  const dialog = await screen.findByRole("dialog", { name: "媒体配置兼容性" });
  expect(dialog.closest(".media-settings")).toBeNull();
  expect(within(dialog).getByText(/legacy_local_unsupported/)).toBeTruthy();
  expect(within(dialog).getByText(/text_to_image/)).toBeTruthy();
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(request).not.toHaveBeenCalledWith("migrateMediaConfig", expect.anything());
});

it.each(["Escape", "button", "backdrop"])("dismisses migration diagnostics with %s while the initial read-only catalogue is pending", async method => {
  const request = install(structuredClone(native.incompatible.settings));
  const original = request.getMockImplementation()!;
  let finish!: (value: Record<string, unknown>) => void;
  request.mockImplementation(async (action, payload) => action === "getImageModelSources"
    ? new Promise(resolve => { finish = resolve; }) : original(action, payload));
  render(<MediaSettings projectRoot="C:/fixture" />);
  const dialog = await screen.findByRole("dialog", { name: "媒体配置兼容性" });
  expect((within(dialog).getByRole("button", { name: "重新检查兼容配置" }) as HTMLButtonElement).disabled).toBe(true);
  if (method === "Escape") fireEvent.keyDown(dialog, { key: "Escape" });
  else if (method === "button") fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
  else fireEvent.mouseDown(dialog.parentElement!);
  try {
    expect(screen.queryByRole("dialog")).toBeNull();
  } finally {
    await act(async () => { finish(await original("getImageModelSources")); });
  }
  await imagePanel();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(request).not.toHaveBeenCalledWith("migrateMediaConfig", expect.anything());
});

it("keeps migration diagnostics open until an explicitly confirmed migration finishes", async () => {
  const request = install(structuredClone(native.incompatible.settings));
  const original = request.getMockImplementation()!;
  let finish!: (value: Record<string, unknown>) => void;
  request.mockImplementation(async (action, payload) => action === "migrateMediaConfig"
    ? new Promise(resolve => { finish = resolve; }) : original(action, payload));
  render(<MediaSettings projectRoot="C:/fixture" />);
  const dialog = await screen.findByRole("dialog", { name: "媒体配置兼容性" });
  const retry = within(dialog).getByRole("button", { name: "重新检查兼容配置" });
  await waitFor(() => expect((retry as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(retry);
  fireEvent.keyDown(dialog, { key: "Escape" });
  fireEvent.mouseDown(dialog.parentElement!);
  expect((within(dialog).getByRole("button", { name: "关闭" }) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByRole("dialog", { name: "媒体配置兼容性" })).toBe(dialog);
  await act(async () => { finish(await original("migrateMediaConfig")); });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(await screen.findByText("兼容检查已完成，仍有需要处理的诊断。")).toBeTruthy();
});

it("resets an unsaved secret and connection draft only on explicit reload", async () => {
  install(); render(<MediaSettings projectRoot="C:/fixture" />); const panel = await imagePanel();
  fireEvent.change(panel.getByLabelText("基础 URL"), { target: { value: "https://unsaved.invalid" } });
  fireEvent.change(panel.getByLabelText("密钥操作"), { target: { value: "replace" } });
  fireEvent.change(panel.getByLabelText("新 API 密钥"), { target: { value: "unsaved-secret" } });
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await waitFor(() => expect((screen.getByRole("tabpanel", { name: "图片连接" }).querySelector('input[autocomplete="off"]') as HTMLInputElement).value).toBe(native.settings.settings.media.text_to_image.base_url));
  expect(screen.queryByLabelText("新 API 密钥")).toBeNull();
});

it("allows an explicit native compatibility retry and keeps unresolved diagnostics visible", async () => {
  const request = install(structuredClone(native.incompatible.settings));
  render(<MediaSettings projectRoot="C:/fixture" />);
  const dialog = await screen.findByRole("dialog", { name: "媒体配置兼容性" });
  await waitFor(() => expect((within(dialog).getByRole("button", { name: "重新检查兼容配置" }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(within(dialog).getByRole("button", { name: "重新检查兼容配置" }));
  await waitFor(() => expect(request).toHaveBeenCalledWith("migrateMediaConfig", { projectRoot: "C:/fixture", expectedDigest: native.incompatible.settings.media.migration.config_digest, confirmed: true }));
  expect(await screen.findByText("兼容检查已完成，仍有需要处理的诊断。")).toBeTruthy();
  expect(screen.queryByText("媒体配置迁移已完成。")).toBeNull();
});

it("switches media tabs with the keyboard while inactive controls remain hidden and inert", async () => {
  install(); render(<MediaSettings projectRoot="C:/fixture" />); await imagePanel();
  const image = screen.getByRole("tab", { name: "图片连接" });
  image.focus(); fireEvent.keyDown(image, { key: "ArrowRight" });
  expect(screen.getByRole("tabpanel", { name: "视频连接" })).toBeTruthy();
  expect(document.getElementById("text_to_image-panel")?.hasAttribute("inert")).toBe(true);
  expect(document.activeElement).toBe(screen.getByRole("tab", { name: "视频连接" }));
});

it.each([
  ["图片连接", "refreshImageModelSources", "图片目录刷新已取消。"],
  ["视频连接", "refreshVideoModelSources", "视频目录刷新已取消。"],
])("cancels only the explicit %s operation and stays pending until its original refresh settles", async (tab, action, cancelledNotice) => {
  const request = install(); const original = request.getMockImplementation()!;
  let finish!: (value: Record<string, unknown>) => void;
  const pending = new Promise<Record<string, unknown>>(resolve => { finish = resolve; });
  request.mockImplementation(async (name, payload) => {
    if (name === action) return pending;
    if (name === "stopMediaModelRefresh") return { type: "media.control", state: "stopping", operation_id: payload?.operationId };
    return original(name, payload);
  });
  render(<MediaSettings projectRoot="C:/fixture" />); await imagePanel();
  fireEvent.click(screen.getByRole("tab", { name: tab }));
  const panel = within(screen.getByRole("tabpanel", { name: tab }));
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  const payload = request.mock.calls.find(call => call[0] === action)?.[1];
  expect(payload).toEqual({ projectRoot: "C:/fixture", operationId: expect.any(String) });
  expect(String(payload?.operationId).length).toBeGreaterThan(0);
  fireEvent.click(panel.getByRole("button", { name: "停止刷新" }));
  await waitFor(() => expect(request).toHaveBeenCalledWith("stopMediaModelRefresh", payload));
  expect(await screen.findByText("正在停止目录刷新，等待原请求结束…")).toBeTruthy();
  expect((panel.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled).toBe(true);
  expect((panel.getByRole("button", { name: "停止刷新" }) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.queryByText(cancelledNotice)).toBeNull();
  await act(async () => { finish({ ...(await original(action)), operation_id: payload?.operationId, project_root: "C:/fixture", cancelled: true }); });
  expect(await screen.findByText(cancelledNotice)).toBeTruthy();
  expect((panel.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled).toBe(false);
  expect(panel.queryByRole("button", { name: "停止刷新" })).toBeNull();
  expect(request.mock.calls.filter(call => call[0] === action)).toHaveLength(1);
  expect(request.mock.calls.some(call => call[0] === "stopPrompt")).toBe(false);
});

it("preserves a rejected late Stop while the original successful catalogue determines the outcome", async () => {
  const request = install(); const original = request.getMockImplementation()!;
  let finish!: (value: Record<string, unknown>) => void;
  request.mockImplementation(async (action, payload) => {
    if (action === "refreshImageModelSources") return new Promise(resolve => { finish = resolve; });
    if (action === "stopMediaModelRefresh") throw Error("No matching active media operation");
    return original(action, payload);
  });
  render(<MediaSettings projectRoot="C:/fixture" />); const panel = await imagePanel();
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  fireEvent.click(panel.getByRole("button", { name: "停止刷新" }));
  expect(await screen.findByRole("alert")).toHaveProperty("textContent", "No matching active media operation");
  expect((panel.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => { finish({ ...native.images, cancelled: false }); });
  await waitFor(() => expect((panel.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled).toBe(false));
  expect(screen.queryByText("图片目录刷新已取消。")).toBeNull();
  expect(screen.queryByText(/已回滚/)).toBeNull();
});

it("does not attach an old Stop rejection to a newer directory operation", async () => {
  const request = install(); const original = request.getMockImplementation()!;
  let finish!: (value: Record<string, unknown>) => void;
  let rejectStop!: (error: Error) => void;
  request.mockImplementation(async (action, payload) => {
    if (action === "refreshImageModelSources") return new Promise(resolve => { finish = resolve; });
    if (action === "stopMediaModelRefresh") return new Promise((_, reject) => { rejectStop = reject; });
    return original(action, payload);
  });
  render(<MediaSettings projectRoot="C:/fixture" />); const panel = await imagePanel();
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  fireEvent.click(panel.getByRole("button", { name: "停止刷新" }));
  await act(async () => { finish({ ...native.images, cancelled: false }); });
  await waitFor(() => expect((panel.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  await act(async () => { rejectStop(Error("Old operation already ended")); });
  expect(screen.queryByRole("alert")).toBeNull();
  expect((panel.getByRole("button", { name: "停止刷新" }) as HTMLButtonElement).disabled).toBe(false);
  await act(async () => { finish({ ...native.images, cancelled: false }); });
});

it("labels saved-disabled image generation even when its model card remains and the draft is checked", async () => {
  const settings = structuredClone(native.settings.settings);
  settings.media.text_to_image.enabled = false;
  const request = install(settings);
  render(<MediaSettings projectRoot="C:/fixture" />);
  const panel = await imagePanel();
  const id = native.images.imageModels.sources[0].models[0].id;
  expect(await panel.findByRole("button", { name: "选择模型 " + id })).toBeTruthy();
  const checkbox = panel.getByRole("checkbox", { name: "启用连接" }) as HTMLInputElement;
  expect(checkbox.checked).toBe(false);
  expect(panel.getByRole("status")).toHaveProperty("textContent", "图片连接: 已禁用");
  fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(true);
  expect(panel.getByRole("status")).toHaveProperty("textContent", "图片连接: 已禁用");
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources"]);
});

it("does not label a saved-enabled image connection as disabled merely because the catalogue is empty", async () => {
  const settings = structuredClone(native.settings.settings);
  settings.media.text_to_image.enabled = true;
  const request = install(settings);
  const original = request.getMockImplementation()!;
  request.mockImplementation(async (action, payload) => action === "getImageModelSources"
    ? { type: "image-models", imageModels: { active_source: "openai", active_model: null, sources: [] } }
    : original(action, payload));
  render(<MediaSettings projectRoot="C:/fixture" />);
  const panel = await imagePanel();
  await waitFor(() => expect((panel.getByRole("button", { name: "刷新目录" }) as HTMLButtonElement).disabled).toBe(false));
  expect(panel.queryByText("图片连接: 已禁用")).toBeNull();
  expect(panel.getByText(/当前目录未返回模型条目/)).toBeTruthy();
  expect(request.mock.calls.map(([action]) => action)).toEqual(["listSettings", "getImageModelSources", "getVideoModelSources"]);
});
