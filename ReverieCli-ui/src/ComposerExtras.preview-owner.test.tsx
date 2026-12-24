// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AttachmentCards, InputContext, type InputControls } from "./ComposerExtras";
import type { ComposerAttachment } from "../electron/attachments";

const A = { projectRoot: "C:/workspace-a", sessionId: "shared-session" };
const attachment = (id: string): ComposerAttachment => ({
  id, name: `${id}.png`, relativePath: `${id}.png`, size: 20,
  status: "ready", kind: "reference", version: "original", thumbnail: "data:image/png;base64,thumb",
});
const original = attachment("original");
const other = attachment("other");
const remove = vi.fn();
function tree(owner: typeof A & { assistantId?: "aio" }, item: ComposerAttachment) {
  const controls: InputControls = {
    ...owner, behavior: "queue", setBehavior: vi.fn(),
    streaming: true, streamReady: true, streamSettingBusy: false, streamRequired: false,
    toggleStreaming: vi.fn(), paste: vi.fn(), moveAttachment: vi.fn(), retryAttachment: vi.fn(),
    closeMentions: vi.fn(), error: "", status: "", queue: [], queuePaused: false,
    editQueue: vi.fn(), moveQueue: vi.fn(), deleteQueue: vi.fn(), resumeQueue: vi.fn(),
    forceStop: vi.fn(), vision: true, running: false, approval: false, sessionStates: {}, steer: vi.fn(),
  };
  return <InputContext.Provider value={controls}><AttachmentCards items={[item]} remove={remove} /></InputContext.Provider>;
}
function mountPending() {
  let finish!: (value: unknown) => void;
  const workbench = vi.fn(() => new Promise<unknown>(resolve => { finish = resolve; }));
  vi.stubGlobal("reverie", { workbench });
  const view = render(tree(A, original));
  const opener = screen.getByRole("button", { name: /^original.png/ });
  fireEvent.click(opener);
  expect(screen.getByRole("dialog")).toBeTruthy();
  return { view, opener, workbench, finish: () => act(async () => finish({ kind: "image", version: "current", url: "data:image/png;base64,original" })) };
}
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

it.each([
  ["another ordinary session in the same project", { ...A, sessionId: "session-b" }],
  ["the same session ID in another project", { ...A, projectRoot: "C:/workspace-b" }],
  ["the same project and ID in AiO", { ...A, assistantId: "aio" as const }],
])("closes an old preview immediately when switching to %s", async (_label, owner) => {
  const { view, opener, workbench, finish } = mountPending();
  view.rerender(tree(owner, other));
  expect.soft(screen.queryByRole("dialog")).toBeNull();
  expect.soft(workbench.mock.calls).toEqual([["preview", { projectRoot: A.projectRoot, file: original.relativePath }]]);
  expect.soft(opener.isConnected).toBe(false);
  await finish();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button", { name: /^other.png/ })).toBeTruthy();
});

it("keeps the pending same-owner preview and restores its opener when dismissed", async () => {
  const { view, opener, workbench, finish } = mountPending();
  view.rerender(tree({ ...A }, { ...original }));
  expect(screen.getByRole("dialog")).toBeTruthy();
  await finish();
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByRole("img").getAttribute("src")).toBe("data:image/png;base64,original");
  expect(workbench).toHaveBeenCalledTimes(1);
  fireEvent.keyDown(within(dialog).getByRole("button", { name: "关闭" }), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(opener);
});
