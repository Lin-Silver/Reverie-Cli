import { transcriptDisplayFlag } from "../electron/transcript-display-preference";
import { normalizeDisplayNamePreference } from "../electron/display-name-preference";
import { normalizeUiLanguage, type UiLanguage } from "./i18n";
import { normalizeViewDisplayPreferences, type ViewDisplayPreference } from "../electron/view-display-preferences";
import { DEFAULT_PINNED_PAGES, NAVIGATION_PAGES, normalizePageOrder, normalizePinnedPages, type NavigationPage } from "../electron/navigation-preferences";
import {
  INSPECTOR_DEFAULT_WIDTH,
  SIDEBAR_DEFAULT_WIDTH,
  clampInspectorWidth,
  clampSidebarWidth,
} from "./layout";

export type AccentPreference = "violet" | "blue" | "teal" | "rose" | "amber";
export type UiVariant = "classic" | "liquid-glass";
export type StartupModePreference = "gui" | "tui";
export type FontSizePreference = "compact" | "comfortable" | "large";
export type MessageWidthPreference = "focused" | "balanced" | "wide";
export type BackgroundPreset = "none" | "aurora-archive" | "moss-library" | "ember-manuscript" | "liquid-glass" | "custom";

export interface UiPreferences {
  uiVariant: UiVariant;
  language: UiLanguage;
  userDisplayName: string;
  userAvatarUrl: string;
  startupMode: StartupModePreference;
  accent: AccentPreference;
  fontSize: FontSizePreference;
  messageWidth: MessageWidthPreference;
  backgroundPreset: BackgroundPreset;
  backgroundUrl: string;
  backgroundName: string;
  backgroundOpacity: number;
  backgroundBlur: number;
  backgroundDim: number;
  showReasoning: boolean;
  expandReasoning: boolean;
  showToolCalls: boolean;
  showToolResults: boolean;
  expandToolResults: boolean;
  showLiveActivity: boolean;
  /** Whether the RTP provider board expands each provider's contract detail. */
  rtpProviderDetails: boolean;
  inspectorOpen: boolean;
  sidebarWidth: number;
  inspectorWidth: number;
  recentProjects: string[];
  archivedSessions: Record<string, string[]>;
  viewPresentations: Record<string, ViewDisplayPreference>;
  navigationPinned: NavigationPage[];
  navigationOrder: NavigationPage[];
}

export const DEFAULT_UI_PREFERENCES: UiPreferences = {
  uiVariant: "classic",
  language: "zh-CN",
  userDisplayName: "",
  userAvatarUrl: "",
  startupMode: "gui",
  accent: "violet",
  fontSize: "comfortable",
  messageWidth: "balanced",
  backgroundPreset: "none",
  backgroundUrl: "",
  backgroundName: "",
  backgroundOpacity: 0.9,
  backgroundBlur: 0,
  backgroundDim: 0.12,
  // Default to all content; transcript display presets can hide categories.
  showReasoning: true,
  expandReasoning: true,
  showToolCalls: true,
  showToolResults: true,
  expandToolResults: false,
  showLiveActivity: true,
  // Off by default: the board's job is to be scannable at a glance, and the
  // per-service contract detail is several screens of it.
  rtpProviderDetails: false,
  inspectorOpen: false,
  sidebarWidth: SIDEBAR_DEFAULT_WIDTH,
  inspectorWidth: INSPECTOR_DEFAULT_WIDTH,
  recentProjects: [],
  archivedSessions: {},
  viewPresentations: {},
  navigationPinned: [...DEFAULT_PINNED_PAGES],
  navigationOrder: [...NAVIGATION_PAGES],
};

function enumValue<T extends string>(value: unknown, values: readonly T[], fallback: T): T {
  return values.includes(value as T) ? value as T : fallback;
}

// Missing or malformed legacy preference values are not explicit zero.
// Retain numeric strings from older configurations, but not JS coercions.
function numericPreference(value: unknown): number {
  if (typeof value === "number") return value;
  return typeof value === "string" && value.trim() !== "" ? Number(value) : Number.NaN;
}

function clamp(value: unknown, minimum: number, maximum: number, fallback: number): number {
  const number = numericPreference(value);
  return Number.isFinite(number) ? Math.min(maximum, Math.max(minimum, number)) : fallback;
}

function stringList(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return [...new Set(value.map((item) => String(item ?? "").trim()).filter(Boolean))];
}

export function normalizeUiPreferences(value: unknown): UiPreferences {
  const source = value && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown>
    : {};
  const rawArchives = source.archivedSessions && typeof source.archivedSessions === "object" && !Array.isArray(source.archivedSessions)
    ? source.archivedSessions as Record<string, unknown>
    : {};
  return {
    uiVariant: enumValue(source.uiVariant, ["classic", "liquid-glass"], DEFAULT_UI_PREFERENCES.uiVariant),
    language: normalizeUiLanguage(source.language),
    userDisplayName: normalizeDisplayNamePreference(source.userDisplayName),
    userAvatarUrl: typeof source.userAvatarUrl === "string" && source.userAvatarUrl.length <= 512 * 1024 && /^data:image\/png;base64,[A-Za-z0-9+/]+={0,2}$/.test(source.userAvatarUrl) ? source.userAvatarUrl : "",
    startupMode: enumValue(source.startupMode, ["gui", "tui"] as const, DEFAULT_UI_PREFERENCES.startupMode),
    accent: enumValue(source.accent, ["violet", "blue", "teal", "rose", "amber"] as const, DEFAULT_UI_PREFERENCES.accent),
    fontSize: enumValue(source.fontSize, ["compact", "comfortable", "large"] as const, DEFAULT_UI_PREFERENCES.fontSize),
    messageWidth: enumValue(source.messageWidth, ["focused", "balanced", "wide"] as const, DEFAULT_UI_PREFERENCES.messageWidth),
    backgroundPreset: enumValue(
      source.backgroundPreset,
      ["none", "aurora-archive", "moss-library", "ember-manuscript", "liquid-glass", "custom"] as const,
      source.backgroundUrl ? "custom" : DEFAULT_UI_PREFERENCES.backgroundPreset,
    ),
    backgroundUrl: String(source.backgroundUrl ?? ""),
    backgroundName: String(source.backgroundName ?? ""),
    backgroundOpacity: clamp(source.backgroundOpacity, 0, 1, DEFAULT_UI_PREFERENCES.backgroundOpacity),
    backgroundBlur: clamp(source.backgroundBlur, 0, 24, DEFAULT_UI_PREFERENCES.backgroundBlur),
    backgroundDim: clamp(source.backgroundDim, 0, 0.8, DEFAULT_UI_PREFERENCES.backgroundDim),
    showReasoning: transcriptDisplayFlag(source.showReasoning, DEFAULT_UI_PREFERENCES.showReasoning),
    expandReasoning: transcriptDisplayFlag(source.expandReasoning, DEFAULT_UI_PREFERENCES.expandReasoning),
    showToolCalls: transcriptDisplayFlag(source.showToolCalls, DEFAULT_UI_PREFERENCES.showToolCalls),
    showToolResults: transcriptDisplayFlag(source.showToolResults, DEFAULT_UI_PREFERENCES.showToolResults),
    expandToolResults: transcriptDisplayFlag(source.expandToolResults, DEFAULT_UI_PREFERENCES.expandToolResults),
    showLiveActivity: transcriptDisplayFlag(source.showLiveActivity, DEFAULT_UI_PREFERENCES.showLiveActivity),
    rtpProviderDetails: source.rtpProviderDetails === undefined ? DEFAULT_UI_PREFERENCES.rtpProviderDetails : Boolean(source.rtpProviderDetails),
    inspectorOpen: source.inspectorOpen === undefined ? DEFAULT_UI_PREFERENCES.inspectorOpen : Boolean(source.inspectorOpen),
    sidebarWidth: clampSidebarWidth(numericPreference(source.sidebarWidth)),
    inspectorWidth: clampInspectorWidth(numericPreference(source.inspectorWidth)),
    recentProjects: stringList(source.recentProjects).slice(0, 12),
    archivedSessions: Object.fromEntries(
      Object.entries(rawArchives).map(([project, sessions]) => [project, stringList(sessions)]),
    ),
    viewPresentations: normalizeViewDisplayPreferences(source.viewPresentations),
    navigationPinned: normalizePinnedPages(source.navigationPinned),
    navigationOrder: normalizePageOrder(source.navigationOrder),
  };
}

export function backgroundPresetUrl(preset: BackgroundPreset): string {
  if (preset === "none" || preset === "custom") return "";
  const baseUrl = typeof document === "undefined" ? "file:///" : document.baseURI;
  return new URL(`backgrounds/${preset}.${preset === "liquid-glass" ? "svg" : "webp"}`, baseUrl).href;
}

export function effectiveBackgroundUrl(preferences: UiPreferences): string {
  return preferences.backgroundPreset === "custom"
    ? preferences.backgroundUrl
    : backgroundPresetUrl(preferences.backgroundPreset);
}

export function applyUiPreferences(preferences: UiPreferences): void {
  const root = document.documentElement;
  const backgroundUrl = effectiveBackgroundUrl(preferences);
  root.lang = preferences.language;
  root.dataset.ui = preferences.uiVariant;
  root.dataset.accent = preferences.accent;
  root.dataset.fontSize = preferences.fontSize;
  root.dataset.messageWidth = preferences.messageWidth;
  root.style.setProperty("--background-opacity", String(preferences.backgroundOpacity));
  root.style.setProperty("--background-blur", `${preferences.backgroundBlur}px`);
  root.style.setProperty("--background-dim", String(preferences.backgroundDim));
  root.style.setProperty(
    "--workspace-background-image",
    backgroundUrl ? `url("${backgroundUrl.replaceAll('"', "%22")}")` : "none",
  );
  root.classList.toggle("has-workspace-background", Boolean(backgroundUrl));
}
