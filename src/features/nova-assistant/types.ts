/** Screen corner the dot sits in; also the panel corner it grows out of. */
export type DotCorner = "bottomRight" | "bottomLeft" | "topRight" | "topLeft";
/** Where the dot lives until it is dragged: in the taskbar or a desktop corner. */
export type DotPlacement = "taskbar" | "corner";
export type DotStyle = "glass" | "orb" | "solid" | "ring" | "liquid" | "pearl" | "halo" | "mono" | "aura";

/** Mirrors `DotLook` in src-tauri/src/assistant.rs. */
export interface DotLook {
  style: DotStyle;
  /** Logical px, 16–56. */
  diameter: number;
  /** Opacity at rest in percent (25–100); hovering or activity shows it fully. */
  idleOpacity: number;
  /** "accent", "white" or "#rrggbb". */
  color: string;
  glow: boolean;
  breathe: boolean;
  icon: boolean;
  activity: boolean;
  /** Gap to the screen edges in a corner (logical px, 0–48). */
  edgeGap: number;
}

export const DEFAULT_DOT_LOOK: DotLook = { style: "glass", diameter: 24, idleOpacity: 70, color: "accent", glow: false, breathe: false, icon: true, activity: true, edgeGap: 12 };

/** Mirrors `AssistantStatus` in src-tauri/src/assistant.rs. */
export interface AssistantStatus {
  enabled: boolean;
  placement: DotPlacement;
  corner: DotCorner;
  look: DotLook;
  /** The taskbar can host the dot (it doesn't hide itself). */
  taskbarAvailable: boolean;
  /** Global shortcut such as "Ctrl+Alt+Space"; empty means none. */
  shortcut: string;
  /** Keep NOVA running for the assistant when the main window is closed. */
  background: boolean;
  /** Hide the dot while a fullscreen app, game or presentation is in front. */
  hideInFullscreen: boolean;
  /** The dot sits where the user dragged it instead of in `corner`. */
  customPosition: boolean;
  /** The dot sits in the taskbar right now (at its own spot there if `customPosition`). */
  docked: boolean;
  /** The panel stays where it is, and stays open when NOVA's main window comes up. */
  panelPinned: boolean;
  /** Why the saved shortcut couldn't be registered (e.g. taken by another app). */
  shortcutError: string | null;
  defaultShortcut: string;
  panelOpen: boolean;
  /** Nova Island carries the dot ("Island only"), so the dot has no window of its own. */
  inIsland?: boolean;
}

export type AssistantPrefsUpdate = Pick<AssistantStatus, "enabled" | "placement" | "corner" | "look" | "shortcut" | "background" | "hideInFullscreen">;

export interface DotView {
  look: DotLook;
  panelOpen: boolean;
}

/** "Hey NOVA" or a double clap opened the panel; mirrors `WakeCall` in assistant.rs. */
export interface WakeCall {
  source: "phrase" | "clap" | "schedule";
  /** Start listening for a spoken request. */
  listen: boolean;
  /** Play the wake sound. */
  chime: boolean;
  /** A game fills the screen: answer by voice, without the panel. */
  headless?: boolean;
  /** What was said right after the call: goes straight to NOVA AI, without a greeting. */
  request?: string | null;
}

export interface PanelView {
  open: boolean;
  origin: DotCorner;
  wake: WakeCall | null;
  /** The conversation of the panel before this one, which was ended for being idle. */
  snapshot: string | null;
}

/** Everything NOVA AI can be doing; drives the dot, the header and the screen reader. */
export type AssistantState =
  | "idle"
  | "activating"
  | "listening"
  | "processing"
  | "thinking"
  | "searching"
  | "analyzingScreen"
  | "executing"
  | "speaking"
  | "completed"
  | "error";

export type Risk = "safe" | "confirm" | "high";

/** Mirrors `Forecast` in src-tauri/src/live.rs, as far as NOVA's card shows it. */
export interface Forecast {
  current: { temperature: number; weatherCode: number; isDay: boolean };
  daily: { date: string; weatherCode: number; max: number; min: number }[];
  temperatureUnit: string;
}

export interface FileHit {
  path: string;
  name: string;
  ext: string;
  folder: string;
  kind: string;
  size: number;
  modified: number;
  snippet: string | null;
}

export interface SavedDocument {
  path: string;
  name: string;
  folder: string;
  size: number;
  format: "pdf" | "md" | "txt" | "html";
}

/** Mirrors `Video` in src-tauri/src/agent/youtube.rs. */
export interface VideoInfo {
  id: string;
  title: string;
  channel: string;
  length: string | null;
  age: string | null;
  live: boolean;
}

export type ToolCard =
  | { kind: "files"; hits: FileHit[]; source: "index" | "live" }
  | { kind: "document"; document: SavedDocument }
  | { kind: "screenshot"; label: string; dataUrl: string }
  | { kind: "app"; name: string }
  | { kind: "path"; path: string }
  | { kind: "link"; url: string; title: string }
  | { kind: "productivity"; label: string; detail: string }
  | { kind: "freed"; bytes: number; items: { label: string; bytes: number }[]; freeNow: number }
  | { kind: "music"; title: string }
  | { kind: "game"; name: string; launcher: string; ready: boolean }
  | { kind: "timer"; id: number; label: string; endsAt: number; seconds: number }
  | { kind: "weather"; place: string; forecast: Forecast }
  | { kind: "speed"; megabits: number; pingMs: number }
  | { kind: "system"; cpu: number | null; memoryUsed: number; memoryTotal: number; gpu: number | null; top: { name: string; cpu: number; memory: number }[] }
  | { kind: "power"; action: "shutdown" | "restart"; at: number }
  | { kind: "finderHint" }
  | { kind: "videos"; videos: VideoInfo[]; playing: boolean }
  | { kind: "facts"; icon: "clip" | "volume" | "routine" | "watch" | "memory" | "tidy" | "pronunciation"; title: string; lines: string[] };

/** Mirrors `AgentEvent` in src-tauri/src/agent/mod.rs. */
export type AgentEvent =
  | { type: "status"; state: "thinking" | "searching" | "analyzingScreen" | "executing" | "completed" | "error"; detail: string | null }
  | { type: "text"; text: string }
  | { type: "toolStarted"; id: string; name: string; title: string; risk: Risk }
  | { type: "confirmRequired"; id: string; title: string; detail: string | null; risk: Risk }
  | { type: "toolFinished"; id: string; ok: boolean; summary: string; card: ToolCard | null }
  | { type: "usage"; provider: string; model: string; inputTokens: number; outputTokens: number; cacheReadTokens?: number; cacheWriteTokens?: number; costUsd: number | null }
  | { type: "done" }
  | { type: "failed"; error: string };

export interface AttachmentView {
  label: string;
  kind: "image" | "text";
  preview: string | null;
}

export interface CaptureTargets {
  screens: { index: number; label: string; primary: boolean; width: number; height: number; current: boolean }[];
  window: string | null;
}

export type CaptureTarget = { kind: "screen"; index: number } | { kind: "window" };

export type ProviderId = "anthropic" | "openai" | "gemini";

export interface AgentPrefs {
  provider: ProviderId | null;
  models: Partial<Record<ProviderId, string>>;
  effort: "low" | "medium" | "high";
  monthlyLimitUsd: number | null;
  speakReplies: boolean;
  voice: string;
  speechRate: number;
  speechVolume: number;
  language: string;
  /** The microphone opens again after a reply to a spoken request. */
  keepListening: boolean;
  /** Tools run without asking first, at the user's own risk. Wins over `balanced`. */
  autoMode: boolean;
  /** "Ausgewogen": everyday things run without asking, important ones are still asked (1.12.2). */
  balanced?: boolean;
  /** NOVA keeps notes about the user between conversations. */
  memory: boolean;
}

export interface UsageTotals {
  requests: number;
  inputTokens: number;
  outputTokens: number;
  costMicros: number;
  unpricedRequests: number;
}

/** Mirrors `AgentStatus` in src-tauri/src/agent/mod.rs. */
export interface AgentStatus {
  prefs: AgentPrefs;
  activeProvider: string | null;
  activeModel: string | null;
  keys: Record<ProviderId, boolean>;
  usageThisMonth: UsageTotals;
  running: boolean;
}

export interface ActionEntry {
  id: number;
  at: number;
  tool: string;
  title: string;
  risk: Risk;
  status: "done" | "failed" | "declined";
  detail: string;
}

export interface FinderStatus {
  folders: { path: string; files: number; exists: boolean }[];
  content: boolean;
  progress: { running: boolean; scanned: number; indexed: number; current: string | null; lastFinished: number | null; error: string | null };
}

export const ASSISTANT_EVENTS = {
  /** → panel: show yourself, growing out of `origin`. */
  expand: "assistant://expand",
  /** → panel: play the exit animation, then report `generation` back. */
  collapse: "assistant://collapse",
  /** → dot: the panel opened or closed. */
  panel: "assistant://panel",
  /** → dot: its size changed. */
  dot: "assistant://dot",
  /** → everyone: assistant preferences changed. */
  prefs: "assistant://prefs",
  /** main → assistant windows: accent, glass or motion changed. */
  appearance: "nova://appearance",
  /** → main: show a page (and settings section). */
  navigate: "nova://navigate",
  /** panel → dot: what NOVA AI is doing right now. */
  activity: "assistant://activity",
  /** → everyone: NOVA AI provider, voice or limit settings changed. */
  agent: "assistant://agent",
  /** → everyone: NOVA Finder indexing progress. */
  finder: "finder://progress",
  /** → panel: a timer has run out. */
  timer: "assistant://timer",
  /** → panel: NOVA speaks up by itself, something it was keeping an eye on happened. */
  notice: "assistant://notice",
  /** → panel (already open): "Hey NOVA" or a double clap. */
  wake: "assistant://wake",
  /** → panel (closed for a while): end yourself if nothing is under way, to give your memory back. */
  retire: "assistant://retire",
  /** → everyone: wake listening status changed. */
  wakeStatus: "wake://status",
  /** → main: what the wake listener heard (only during a test). */
  wakeHeard: "wake://heard",
} as const;
