import { listen } from "@tauri-apps/api/event";
import { callNative, isDesktop } from "@/lib/native";
import { keepAsWritten } from "./normalize.de";

/** Mirrors `Entry` in src-tauri/src/pronunciation.rs. */
export interface PronunciationEntry {
  id: string;
  /** As it is written; never changed in any text NOVA shows. */
  word: string;
  language: "de" | "en";
  /** IPA (eSpeak NG's symbols) for NOVA's own voices; empty until eSpeak NG made it. */
  ipa: string;
  /** How it sounds, in ordinary letters: what Windows and online voices get. */
  respelling: string | null;
  context: string | null;
  source: "typed" | "voice";
  /** What NOVA's offline recognizer heard when the user said it. */
  heard: string | null;
  createdAt: number;
  updatedAt: number;
}

export const PRONUNCIATION_CHANGED = "pronunciation://changed";

function escape(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * `text` with each dictionary word that has a respelling replaced by it, for
 * voices that only take text (Windows voices). Whole words only, any case, the
 * longest entry first — as the backend matches (src-tauri/src/speech/lexicon.rs).
 */
export function respell(text: string, entries: readonly Pick<PronunciationEntry, "word" | "respelling">[]): string {
  const usable = entries.filter((entry) => entry.word.trim() && entry.respelling?.trim());
  if (!usable.length || !text) return text;
  const sorted = [...usable].sort((a, b) => [...b.word.trim()].length - [...a.word.trim()].length);
  const pattern = (word: string) => {
    const body = word.trim().split(/\s+/).map(escape).join("\\s+");
    const start = /^[\p{L}\p{N}]/u.test(word.trim()) ? "(?<![\\p{L}\\p{N}])" : "";
    const end = /[\p{L}\p{N}]$/u.test(word.trim()) ? "(?![\\p{L}\\p{N}])" : "";
    return `${start}${body}${end}`;
  };
  const matcher = new RegExp(sorted.map((entry) => `(${pattern(entry.word)})`).join("|"), "giu");
  return text.replace(matcher, (...groups: unknown[]) => {
    const index = groups.slice(1, sorted.length + 1).findIndex((group) => group !== undefined);
    return sorted[index]?.respelling?.trim() ?? String(groups[0]);
  });
}

let entries: PronunciationEntry[] = [];
let loading: Promise<void> | null = null;

async function refresh(): Promise<void> {
  try {
    const list = await callNative<PronunciationEntry[]>("pronunciation_list");
    entries = Array.isArray(list) ? list : [];
  } catch {
    entries = [];
  }
  // Words with an entry keep their spelling through the German text preparation too.
  keepAsWritten(entries.map((entry) => entry.word));
}

/** Loads the dictionary once per window and follows its changes. */
export function loadPronunciations(): Promise<void> {
  if (loading) return loading;
  if (!isDesktop()) return Promise.resolve();
  loading = refresh();
  void listen(PRONUNCIATION_CHANGED, () => void refresh()).catch(() => {});
  return loading;
}

/** `text` as a Windows voice should get it. */
export function respellForVoice(text: string): string {
  return respell(text, entries);
}
