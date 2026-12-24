// @vitest-environment jsdom

import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { DEFAULT_UI_PREFERENCES } from "./preferences";
import type { UiLanguage } from "./i18n";
import type { DesktopState, SessionState } from "./types";

function savedTurnFixture(language: UiLanguage) {
  const first: SessionState = {
    id: "saved-task", name: "Saved conversation", created_at: "2026-07-18T10:00:00Z",
    updated_at: "2026-07-18T10:00:00Z", messages: [{ role: "user", content: "Saved work" }],
    metadata: { prompt_run: { state: "interrupted", prompt: "Saved work" } },
  };
  const second: SessionState = {
    ...first, id: "other-task", name: "Other conversation",
    messages: [{ role: "user", content: "Unrelated work" }], metadata: {},
  };
  const model = { id: "fixture-model", display_name: "Fixture Model", provider: "openai-chat" };
  const state: DesktopState = {
    protocol_version: 1, core: { version: "fixture", interface_version: "1", release_status: "test" },
    workspace: {
      project_root: "C:/fixture", project_name: "fixture", project_data_dir: "C:/fixture/.reverie",
      config_path: "C:/fixture/.reverie/config.json", mode: "reverie", active_source: "fixture",
      active_model: model, index_ready: true,
      context_engine: { ready: true, indexing: false, files: 0, symbols: 0, progress: 100, label: "Ready", automatic_retrieval: true },
    },
    models: { active_source: "fixture", active_model: model, sources: [] },
    settings: { items: [], config_path: "C:/fixture/.reverie/config.json", workspace_mode: true },
    sessions: { current_session_id: first.id, items: [first, second].map(session => ({ ...session, message_count: session.messages.length })) },
    plugins: { summary: {}, records: [] },
    skills: { count: 0, invalid_count: 0, shadowed_count: 0, records: [], errors: [], shadowed: [],
      pinned: { max: 4, keys: [], names: [], unresolved: [] } },
    commands: { sections: [], items: [] },
    recovery: { summary: {}, checkpoints: [], operations: [] },
  };

  let finish!: () => void;
  const resumeGate = new Promise<void>(resolve => { finish = resolve; });
  const request = vi.fn(async (action: string, payload: Record<string, unknown> = {}) => {
    if (action === "initialize" || action === "getState") return { type: "state", state };
    if (action === "getSession") return {
      type: "session", session: payload.sessionId === second.id ? second : first, sessions: state.sessions,
    };
    if (action === "getModelSources") return { type: "models", models: state.models };
    if (action === "getContextUsage") return { type: "context.usage", usage: null };
    if (action === "getContextStatus") return { type: "context.status", context_engine: state.workspace.context_engine };
    if (action === "getFileChanges") return { type: "file.changes", changes: [] };
    if (action === "getImageModelSources") return { type: "image-models", imageModels: { sources: [], active_source: "local" } };
    if (action === "resumePrompt") {
      await resumeGate;
      return {
        type: "prompt.result", sessions: state.sessions, recovery: state.recovery,
        result: { success: false, state: "interrupted", output_text: "", thinking_text: "", error: "Fixture resumed turn interrupted",
          session_id: first.id, session_name: first.name, duration_seconds: 0.1, ui_events: [], activity_events: [] },
      };
    }
    throw new Error(`Unexpected fixture request: ${action}`);
  });
  const api = new Proxy({
    request, platform: "win32", versions: {},
    paths: async () => ({ projectRoot: "C:/fixture", kernelPath: "fixture", coreAppRoot: "fixture", runtimeRoot: "fixture" }),
    appearance: async () => ({ theme: "dark", resolved: "dark" }),
    uiPreferences: async () => ({ ...DEFAULT_UI_PREFERENCES, language }),
    gitStatus: async () => null,
  }, {
    get(target, name) {
      if (name in target) return Reflect.get(target, name);
      return String(name).startsWith("on") ? () => () => undefined : async () => null;
    },
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: api });
  return { request, finish, first, second };
}

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new Error("No live network allowed in the task list fixture"))));
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("matchMedia", vi.fn((media: string) => ({
    matches: false, media, addEventListener: vi.fn(), removeEventListener: vi.fn(),
    addListener: vi.fn(), removeListener: vi.fn(), dispatchEvent: vi.fn(),
  })));
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it.each([
  { language: "zh-CN", list: "任务列表", resume: "继续任务" },
  { language: "en-US", list: "Task list", resume: "Continue task" },
] as const)("uses a clearly labeled task disclosure, not a second Continue action ($language)", async copy => {
  const { request, finish, first, second } = savedTurnFixture(copy.language);
  const user = userEvent.setup();
  const calls = () => request.mock.calls.filter(([action]) =>
    ["runPrompt", "stopPrompt", "resumePrompt"].includes(action));
  const assertDisclosure = async () => {
    const disclosure = await screen.findByRole("button", { name: copy.list });
    expect(disclosure.textContent).toBe(copy.list);
    expect(disclosure.getAttribute("data-action")).toBeNull();
    return disclosure;
  };
  render(<App />);
  try {
    const textarea = await screen.findByRole("textbox", { name: /Fixture Model/ }) as HTMLTextAreaElement;
    await user.type(textarea, "Draft to keep");
    const disclosure = await assertDisclosure();
    const resume = screen.getByRole("button", { name: copy.resume });
    expect(screen.getAllByRole("button", { name: copy.resume })).toEqual([resume]);
    expect(resume.classList.contains("composer-action")).toBe(true);

    expect(disclosure.getAttribute("aria-expanded")).toBe("false");
    await user.click(disclosure);
    expect(disclosure.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("list", { name: copy.list })).toBeTruthy();
    await user.keyboard("{Enter}");
    expect(document.activeElement).toBe(disclosure);
    expect(disclosure.getAttribute("aria-expanded")).toBe("false");
    expect(calls()).toEqual([]);

    await user.click(resume);
    await waitFor(() => expect(resume.getAttribute("data-action")).toBe("pause"));
    expect(document.querySelector(".composer-action")).toBe(resume);
    expect(await assertDisclosure()).toBe(disclosure);
    expect(calls()).toEqual([["resumePrompt", { projectRoot: "C:/fixture", sessionId: first.id }]]);
    expect(textarea.value).toBe("Draft to keep");
    await act(async () => finish());
    await screen.findByRole("button", { name: copy.resume });
    expect(await assertDisclosure()).toBe(disclosure);
    for (const selected of [second, first]) {
      await user.click(screen.getByTitle(selected.name));
      await waitFor(() => expect(document.querySelector(".conversation-header strong")?.textContent).toBe(selected.name));
      if (selected === second) expect(screen.queryByRole("button", { name: copy.list })).toBeNull();
    }
    const reopened = await assertDisclosure();
    await user.click(reopened);
    expect(reopened.getAttribute("aria-expanded")).toBe("true");
    expect((screen.getByRole("textbox", { name: /Fixture Model/ }) as HTMLTextAreaElement).value).toBe("Draft to keep");
    expect(calls()).toHaveLength(1);
  } finally {
    await act(async () => finish());
  }
});