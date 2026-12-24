// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { ConversationDisplay, DisplayPresets } from "./ConversationDisplay";
import { I18nProvider } from "./i18n";
import { DEFAULT_UI_PREFERENCES, type UiPreferences } from "./preferences";

afterEach(cleanup);

function DisplayHarness({ saved, update }: { saved: UiPreferences; update: (patch: Partial<UiPreferences>) => void }) {
  const [preferences, setPreferences] = useState(saved);
  const change = (patch: Partial<UiPreferences>) => {
    update(patch);
    setPreferences(current => ({ ...current, ...patch }));
  };
  return <I18nProvider language="en-US">
    <ConversationDisplay preferences={preferences} update={change} />
    <section aria-label="Settings display presets"><DisplayPresets preferences={preferences} update={change} /></section>
  </I18nProvider>;
}

const presetCases = [
  { label: "All content", reasoning: true, tools: true, live: true },
  { label: "Reasoning and replies", reasoning: true, tools: false, live: false },
  { label: "Replies only", reasoning: false, tools: false, live: false },
];

it.each(presetCases)("does not announce $label after the live-activity setting diverges", async ({ label, reasoning, tools, live }) => {
  const user = userEvent.setup();
  const persist = vi.fn();
  render(<DisplayHarness saved={{
    ...DEFAULT_UI_PREFERENCES,
    showReasoning: reasoning, showToolCalls: tools, showToolResults: tools, showLiveActivity: !live,
  }} update={persist} />);
  const trigger = screen.getByRole("button", { name: "Conversation display" });
  const settings = within(screen.getByRole("region", { name: "Settings display presets" }));
  expect(trigger.textContent).toBe("Custom display");
  expect(settings.getByRole("button", { name: new RegExp(label, "i") }).getAttribute("aria-pressed")).toBe("false");
  expect(persist).not.toHaveBeenCalled();

  await user.click(trigger);
  const menu = within(screen.getByRole("dialog", { name: "Conversation display" }));
  const activity = menu.getByRole("switch", { name: "Live activity" });
  expect(activity.getAttribute("aria-checked")).toBe(String(!live));

  activity.focus();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(activity);
  expect(persist.mock.calls).toEqual([[{ showLiveActivity: live }]]);
  expect(trigger.textContent).toBe(label);
  expect(menu.getByRole("button", { name: new RegExp(label, "i") }).getAttribute("aria-pressed")).toBe("true");
  expect(settings.getByRole("button", { name: new RegExp(label, "i") }).getAttribute("aria-pressed")).toBe("true");

  await user.keyboard(" ");
  expect(document.activeElement).toBe(activity);
  expect(persist.mock.calls).toEqual([[{ showLiveActivity: live }], [{ showLiveActivity: !live }]]);
  expect(trigger.textContent).toBe("Custom display");
  expect(menu.getByRole("button", { name: new RegExp(label, "i") }).getAttribute("aria-pressed")).toBe("false");
  expect(settings.getByRole("button", { name: new RegExp(label, "i") }).getAttribute("aria-pressed")).toBe("false");
});

it("applies the established reply preset without changing the existing payload", async () => {
  const user = userEvent.setup();
  const persist = vi.fn();
  render(<DisplayHarness saved={DEFAULT_UI_PREFERENCES} update={persist} />);
  const trigger = screen.getByRole("button", { name: "Conversation display" });
  expect(trigger.textContent).toBe("All content");
  await user.click(trigger);
  const menu = within(screen.getByRole("dialog", { name: "Conversation display" }));
  await user.click(menu.getByRole("button", { name: /Replies only/ }));
  expect(persist.mock.calls).toEqual([[{
    showReasoning: false, expandReasoning: false, showToolCalls: false, showToolResults: false, showLiveActivity: false,
  }]]);
  expect(trigger.textContent).toBe("Replies only");
  expect(menu.getByRole("switch", { name: "Live activity" }).getAttribute("aria-checked")).toBe("false");
});

function mirrorHeldEnter(button: HTMLElement) {
  // jsdom omits the browser's default button activation for raw repeated keydown.
  // Only mirror it when the handler leaves the repeated Enter uncancelled.
  for (let count = 0; count < 4; count++) {
    if (fireEvent.keyDown(button, { key: "Enter", code: "Enter", repeat: true })) {
      fireEvent.click(button, { detail: 0 });
    }
  }
}

it("keeps a display toggle stable while Enter is held, then allows a fresh activation", async () => {
  const user = userEvent.setup(), persist = vi.fn();
  render(<DisplayHarness saved={DEFAULT_UI_PREFERENCES} update={persist} />);
  const trigger = screen.getByRole("button", { name: "Conversation display" });
  await user.click(trigger);
  const menu = within(screen.getByRole("dialog", { name: "Conversation display" }));
  const activity = menu.getByRole("switch", { name: "Live activity" });
  activity.focus();
  await user.keyboard("{Enter}");
  mirrorHeldEnter(activity);
  expect(persist.mock.calls).toEqual([[{ showLiveActivity: false }]]);
  expect(activity.getAttribute("aria-checked")).toBe("false");
  expect(trigger.textContent).toBe("Custom display");
  expect(document.activeElement).toBe(activity);
  await user.keyboard("{Enter}");
  expect(persist.mock.calls).toEqual([[{ showLiveActivity: false }], [{ showLiveActivity: true }]]);
  expect(trigger.textContent).toBe("All content");
  await user.keyboard(" ");
  expect(activity.getAttribute("aria-checked")).toBe("false");
  expect(persist).toHaveBeenCalledTimes(3);
});

it.each(["settings", "menu"] as const)("coalesces held Enter on a display preset in %s without canceling IME keys", async surface => {
  const user = userEvent.setup(), persist = vi.fn();
  render(<DisplayHarness saved={DEFAULT_UI_PREFERENCES} update={persist} />);
  const trigger = screen.getByRole("button", { name: "Conversation display" });
  if (surface === "menu") await user.click(trigger);
  const region = surface === "menu" ? screen.getByRole("dialog", { name: "Conversation display" }) : screen.getByRole("region", { name: "Settings display presets" });
  const preset = within(region).getByRole("button", { name: /Replies only/ });
  preset.focus();
  await user.keyboard("{Enter}");
  mirrorHeldEnter(preset);
  expect(persist).toHaveBeenCalledTimes(1);
  expect(preset.getAttribute("aria-pressed")).toBe("true");
  expect(document.activeElement).toBe(preset);
  expect(fireEvent.keyDown(preset, { key: "Enter", repeat: true, isComposing: true })).toBe(true);
  expect(fireEvent.keyDown(preset, { key: "Enter", repeat: true, keyCode: 229 })).toBe(true);
  expect(persist).toHaveBeenCalledTimes(1);
  // Explicit keyboard retry or pointer activation remains available.
  await user.keyboard("{Enter}");
  await user.click(preset);
  expect(persist).toHaveBeenCalledTimes(3);
});

it.each([
  ["zh-CN", "全部内容", "开启实时活动显示", true, true],
  ["zh-CN", "思考与回复", "关闭实时活动显示", true, false],
  ["zh-CN", "仅模型回复", "关闭实时活动显示", false, false],
  ["en-US", "All content", "results, and live activity", true, true],
  ["en-US", "Reasoning and replies", "Hide tool calls, results, and live activity", true, false],
  ["en-US", "Replies only", "Hide reasoning, tool calls, results, and live activity", false, false],
] as const)("describes the live-activity effect before choosing a preset (%s %s)", async (language, label, effect, reasoning, tools) => {
  const update = vi.fn();
  const user = userEvent.setup();
  render(<I18nProvider language={language}><DisplayPresets preferences={DEFAULT_UI_PREFERENCES} update={update} /></I18nProvider>);
  const card = screen.getByRole("button", { name: new RegExp(label + ".*" + effect) });
  expect(update).not.toHaveBeenCalled();
  await user.click(card);
  expect(update.mock.calls).toEqual([[{ showReasoning: reasoning, expandReasoning: reasoning, showToolCalls: tools, showToolResults: tools, showLiveActivity: tools }]]);
});

it.each([
  ["All content", true],
  ["Reasoning and replies", false],
] as const)("does not select %s when visible reasoning is set to start collapsed", async (label, tools) => {
  const persist = vi.fn(), user = userEvent.setup();
  render(<DisplayHarness saved={{
    ...DEFAULT_UI_PREFERENCES, showReasoning: true, expandReasoning: false,
    showToolCalls: tools, showToolResults: tools, showLiveActivity: tools,
  }} update={persist} />);
  const trigger = screen.getByRole("button", { name: "Conversation display", description: "Custom display" });
  const settings = within(screen.getByRole("region", { name: "Settings display presets" }));
  expect(settings.getByRole("button", { name: new RegExp(label) }).getAttribute("aria-pressed")).toBe("false");
  await user.click(trigger);
  const menu = within(screen.getByRole("dialog", { name: "Conversation display" }));
  const preset = menu.getByRole("button", { name: new RegExp(label) });
  expect(preset.getAttribute("aria-pressed")).toBe("false");
  expect(persist).not.toHaveBeenCalled();
  await user.click(preset);
  expect(screen.getByRole("button", { name: "Conversation display", description: label })).toBe(trigger);
  expect(settings.getByRole("button", { name: new RegExp(label) }).getAttribute("aria-pressed")).toBe("true");
  expect(persist.mock.calls).toEqual([[{
    showReasoning: true, expandReasoning: true, showToolCalls: tools, showToolResults: tools, showLiveActivity: tools,
  }]]);
});

it.each([false, true])("ignores the inactive expansion preference (%s) for replies only", expandReasoning => {
  const persist = vi.fn();
  render(<DisplayHarness saved={{
    ...DEFAULT_UI_PREFERENCES, showReasoning: false, expandReasoning,
    showToolCalls: false, showToolResults: false, showLiveActivity: false,
  }} update={persist} />);
  expect(screen.getByRole("button", { name: "Conversation display", description: "Replies only" })).toBeTruthy();
  expect(screen.getByRole("button", { name: /Replies only/ }).getAttribute("aria-pressed")).toBe("true");
  expect(persist).not.toHaveBeenCalled();
});
