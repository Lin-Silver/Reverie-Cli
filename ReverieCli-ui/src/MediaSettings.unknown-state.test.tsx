// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";
import { I18nProvider, type UiLanguage } from "./i18n";

afterEach(() => cleanup());
const pending = "媒体配置仍需兼容转换，但内核未返回诊断明细。";
const unknown = "媒体配置状态尚未确认。重新读取配置前，保存、选模和目录刷新已停用。";
const diag = "媒体配置兼容性";
const retry = "重新检查兼容配置";
const readActions = ["listSettings", "getImageModelSources", "getVideoModelSources"];

function setup(settings = structuredClone(native.incompatible.settings), failNextRead = false) {
  const fresh = structuredClone(native.settings.settings);
  fresh.media.migration.config_digest = "freshly-confirmed-digest";
  let reads = 0;
  const request = vi.fn(async (action: string, _payload?: Record<string, unknown>) => {
    switch (action) {
      case "listSettings":
        reads++;
        if (reads === 1) return { type: "settings", settings: structuredClone(settings) };
        if (reads === 2 && failNextRead) throw Error("Synthetic configuration reload failure");
        return { type: "settings", settings: structuredClone(fresh) };
      case "getImageModelSources": return structuredClone(native.images);
      case "getVideoModelSources": return { type: "video-models", videoModels: { active_source: "openai", active_model: null, sources: [] } };
      case "migrateMediaConfig": throw Error("Synthetic migration receipt unknown");
      default: throw Error("Unexpected mock action " + action);
    }
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  return request;
}

async function ready() {
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false));
}
async function beginUnknown() {
  const dialog = await screen.findByRole("dialog", { name: diag });
  await waitFor(() => expect(within(dialog).getByRole<HTMLButtonElement>("button", { name: retry }).disabled).toBe(false));
  fireEvent.click(within(dialog).getByRole("button", { name: retry }));
  await within(dialog).findByRole("alert");
  await waitFor(() => expect(within(dialog).getByRole<HTMLButtonElement>("button", { name: "关闭" }).disabled).toBe(false));
  fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
}
function imagePanel() {
  return within(screen.getByRole("tabpanel", { name: "图片连接" }));
}

it.each([
  ["zh-CN", pending, diag, "重新读取配置"],
  ["en-US", "Media configuration still requires compatibility migration, but the kernel returned no diagnostic details.", "Media configuration compatibility", "Reload configuration"],
] as const)("shows passive pending state without a new action on a diagnostic-free required receipt (%s)", async (language, text, button, reload) => {
  const settings = structuredClone(native.incompatible.settings);
  settings.media.diagnostics = [];
  settings.media.migration.required = true;
  const request = setup(settings);
  render(<I18nProvider language={language as UiLanguage}><MediaSettings projectRoot="C:/fixture" /></I18nProvider>);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: reload }).disabled).toBe(false));
  expect(screen.getByText(text).getAttribute("role")).toBe("status");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByRole("button", { name: button })).toBeNull();
  expect(request.mock.calls.map(([action]) => action)).toEqual(readActions);
});

it("blocks old-digest save and direct form submit after unknown migration, while keeping the public draft", async () => {
  const request = setup();
  render(<MediaSettings projectRoot="C:/fixture" />);
  const dialog = await screen.findByRole("dialog", { name: diag });
  await ready();
  fireEvent.click(within(dialog).getByRole("button", { name: "关闭" }));
  const image = imagePanel();
  fireEvent.change(image.getByLabelText("默认模型"), { target: { value: "unsaved-draft" } });
  fireEvent.click(screen.getByRole("button", { name: diag }));
  await beginUnknown();
  expect(screen.getByText(unknown).getAttribute("role")).toBe("status");
  expect((image.getByLabelText("默认模型") as HTMLInputElement).value).toBe("unsaved-draft");
  const save = image.getByRole<HTMLButtonElement>("button", { name: "保存连接" });
  expect(save.closest("fieldset")?.disabled).toBe(true);
  fireEvent.submit(save.closest("form")!);
  expect(request.mock.calls.map(([action]) => action)).toEqual([...readActions, "migrateMediaConfig"]);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新读取配置" }).disabled).toBe(false);
});

it("blocks clean cached model selection and refresh after unknown migration and across a failed read, restoring only after an explicit valid read", async () => {
  const request = setup(undefined, true);
  render(<MediaSettings projectRoot="C:/fixture" />);
  await beginUnknown();
  const model = "选择模型 " + native.images.imageModels.sources[0].models[0].id;
  const assertBlocked = () => {
    const panel = imagePanel();
    expect(panel.getByRole<HTMLButtonElement>("button", { name: "刷新目录" }).disabled).toBe(true);
    return panel;
  };
  let panel = assertBlocked();
  const cached = panel.getByRole<HTMLButtonElement>("button", { name: model });
  expect(cached.disabled).toBe(true);
  fireEvent.click(cached);
  fireEvent.click(panel.getByRole("button", { name: "刷新目录" }));
  expect(request.mock.calls.map(([action]) => action)).toEqual([...readActions, "migrateMediaConfig"]);
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await ready();
  expect(screen.getByRole("alert").textContent).toContain("Synthetic configuration reload failure");
  expect(screen.getByText(unknown)).toBeTruthy();
  panel = assertBlocked();
  expect(panel.queryByRole("button", { name: model })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "重新读取配置" }));
  await ready();
  expect(screen.queryByText(unknown)).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  panel = imagePanel();
  expect(panel.getByRole<HTMLButtonElement>("button", { name: "刷新目录" }).disabled).toBe(false);
  expect(panel.getByRole<HTMLButtonElement>("button", { name: model }).disabled).toBe(false);
  expect(request.mock.calls.map(([action]) => action)).toEqual([...readActions, "migrateMediaConfig", "listSettings", ...readActions]);
});

