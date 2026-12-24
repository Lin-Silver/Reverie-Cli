// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ThinkingToolSummary } from "./ThinkingToolSummary";

const body = "\u9879\u76ee \u4e2d\u6587/\u8ba1\u5212 \u8349\u7a3f.md  \u65b0\u8def\u5f84";
const announcedSuccess = "\u5df2\u590d\u5236";
const announcedFailure = "\u65e0\u6cd5\u590d\u5236\u6458\u8981\uff0c\u8bf7\u9009\u62e9\u6b63\u6587\u540e\u590d\u5236\u3002";
const button = () => screen.getByRole("button", { name: "\u590d\u5236\u6458\u8981" });
const eventWith = (thought: string) => ({ event: "tool_result", arguments: { thought } });
const summary = (thought: string) => <ThinkingToolSummary event={eventWith(thought)} style="full" running={false} />;
const denied = () => new DOMException("Owned synthetic clipboard denial", "NotAllowedError");
const originalClipboard = Object.getOwnPropertyDescriptor(navigator, "clipboard");

afterEach(() => {
  cleanup();
  if (originalClipboard) Object.defineProperty(navigator, "clipboard", originalClipboard);
  else Reflect.deleteProperty(navigator, "clipboard");
});

function stubClipboard() {
  const writeText = vi.fn<(text: string) => Promise<void>>();
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  return writeText;
}

it("clears an older success when the current clipboard attempt is denied and can explicitly retry", async () => {
  const writeText = stubClipboard().mockResolvedValueOnce(undefined).mockRejectedValueOnce(denied()).mockResolvedValueOnce(undefined);
  render(summary(body));
  const control = button();
  await act(async () => fireEvent.click(control));
  expect(button().textContent).toContain(announcedSuccess);
  expect(screen.getByRole("status").textContent).toBe(announcedSuccess);
  await act(async () => fireEvent.click(control));
  expect(screen.getByRole("status").textContent).toBe(announcedFailure);
  expect(button().textContent).not.toContain(announcedSuccess);
  expect(screen.getByRole("status").textContent).not.toContain(announcedSuccess);
  expect(button()).toBe(control);
  expect(control).toHaveProperty("disabled", false);
  await act(async () => fireEvent.click(control));
  expect(button().textContent).toContain(announcedSuccess);
  expect(screen.getByRole("status").textContent).toBe(announcedSuccess);
  expect(screen.queryByText(announcedFailure)).toBeNull();
  expect(writeText.mock.calls).toEqual([[body], [body], [body]]);
});

it("does not let a delayed older success replace a newer failure or follow a different summary", async () => {
  let completeOld!: () => void;
  const old = new Promise<void>(resolve => { completeOld = resolve; });
  const writeText = stubClipboard().mockReturnValueOnce(old).mockRejectedValueOnce(denied()).mockResolvedValueOnce(undefined);
  const app = render(summary(body));
  const control = button();
  fireEvent.click(control);
  await act(async () => fireEvent.click(control));
  expect(screen.getByRole("status").textContent).toBe(announcedFailure);
  await act(async () => completeOld());
  expect(screen.getByRole("status").textContent).toBe(announcedFailure);
  expect(button().textContent).not.toContain(announcedSuccess);
  expect(screen.getByRole("status").textContent).not.toContain(announcedSuccess);
  const next = "\u65b0\u6458\u8981 \u6d4b\u8bd5.txt";
  app.rerender(summary(next));
  expect(screen.queryByText(announcedFailure)).toBeNull();
  expect(button().textContent).not.toContain(announcedSuccess);
  expect(screen.getByRole("status").textContent).not.toContain(announcedSuccess);
  await act(async () => fireEvent.click(button()));
  expect(button().textContent).toContain(announcedSuccess);
  expect(screen.getByRole("status").textContent).toBe(announcedSuccess);
  expect(writeText.mock.calls).toEqual([[body], [body], [next]]);
});

it("announces clipboard success in a persistent polite status without changing the focused button name", async () => {
  let finish!: () => void;
  const writeText = stubClipboard().mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
  render(summary(body));
  const control = button();
  control.focus();
  const area = control.parentElement!;
  const status = () => area.querySelector<HTMLElement>('[role="status"]');
  const initial = status();
  expect(initial?.textContent ?? "").toBe("");
  fireEvent.click(control);
  expect(status()?.textContent ?? "").toBe("");
  await act(async () => finish());
  expect(writeText.mock.calls).toEqual([[body]]);
  expect(document.activeElement).toBe(control);
  expect(button()).toBe(control);
  expect(screen.getByRole("status").textContent).toBe(announcedSuccess);
  expect(status()).toBe(initial);
});
