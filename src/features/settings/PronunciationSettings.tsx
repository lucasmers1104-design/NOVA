import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { listen as listenTo } from "@tauri-apps/api/event";
import { BookA, Check, Mic, Pencil, Play, Plus, Speech, Trash2 } from "lucide-react";
import { type FormEvent, useEffect, useId, useState } from "react";
import { SettingCard } from "@/components/settings-kit";
import { Badge } from "@/components/ui/Badge";
import { Button, IconButton } from "@/components/ui/Button";
import { ConfirmDialog } from "@/components/ui/ConfirmDialog";
import { SegmentedControl } from "@/components/ui/SegmentedControl";
import { PRONUNCIATION_CHANGED, type PronunciationEntry } from "@/features/nova-assistant/speech/pronunciation";
import { notify, notifyError } from "@/features/notifications/store";
import { cn } from "@/lib/cn";
import { callNative, isDesktop } from "@/lib/native";
import { FIELD, SettingsNotice, SettingsSection } from "./SettingsLayout";

/** Mirrors `Saved` in src-tauri/src/pronunciation.rs. */
interface Saved {
  entry: PronunciationEntry;
  unknown: string[];
  note: string | null;
}

/** Mirrors `Heard`: what NOVA's offline recognizer understood, and its IPA by German and English rules. */
export interface Heard {
  heard: string;
  candidates: { language: "de" | "en"; ipa: string }[];
  note: string | null;
}

/** Mirrors `Draft`. */
interface Draft {
  id: string | null;
  word: string;
  language: "de" | "en";
  respelling: string | null;
  ipa: string | null;
  context: string | null;
  source: "typed" | "voice" | null;
  heard: string | null;
}

export const PRONUNCIATION_KEY = ["pronunciation"];
const LANGUAGES = [
  { value: "de", label: "Deutsch" },
  { value: "en", label: "Englisch" },
] as const;
const LANGUAGE_NAME = { de: "Deutsch", en: "Englisch" } as const;

/** Plays a WAV from the backend; resolves when it is over. */
async function playWav(data: ArrayBuffer): Promise<void> {
  const url = URL.createObjectURL(new Blob([data], { type: "audio/wav" }));
  const audio = new Audio(url);
  await new Promise<void>((resolve) => {
    audio.onended = () => resolve();
    audio.onerror = () => resolve();
    audio.play().catch(() => resolve());
  });
  URL.revokeObjectURL(url);
}

/** Says `word` with the user's NOVA voice, as `ipa` or the IPA of `respelling`. */
async function preview(word: string, language: "de" | "en", respelling: string | null, ipa: string | null): Promise<void> {
  try {
    const wav = await callNative<ArrayBuffer>("pronunciation_preview", { word, language, respelling, ipa });
    await playWav(wav);
  } catch (error) {
    notifyError("Die Vorschau ging nicht", error);
  }
}

const blank = (text: string) => (text.trim() ? text.trim() : null);

/** Add or change one entry. `entry`: the one being changed. */
function EntryForm({ entry, onDone }: { entry?: PronunciationEntry; onDone?: () => void }) {
  const client = useQueryClient();
  const id = useId();
  const [word, setWord] = useState(entry?.word ?? "");
  const [language, setLanguage] = useState<"de" | "en">(entry?.language ?? "de");
  const [respelling, setRespelling] = useState(entry?.respelling ?? "");
  const [context, setContext] = useState(entry?.context ?? "");
  // IPA that goes along as it is: an entry's own, a picked candidate's, or typed by hand.
  // A new respelling or language makes it again from the respelling.
  const [ipa, setIpa] = useState<string | null>(entry?.ipa || null);
  const [learned, setLearned] = useState<{ heard: string } | null>(entry?.source === "voice" ? { heard: entry.heard ?? "" } : null);
  const [heard, setHeard] = useState<Heard | null>(null);
  const [playing, setPlaying] = useState(false);

  const save = useMutation({
    mutationFn: (draft: Draft) => callNative<Saved>("pronunciation_save", { entry: draft }),
    onSuccess: (saved) => {
      void client.invalidateQueries({ queryKey: PRONUNCIATION_KEY });
      if (saved.unknown.length) notify("Nicht jeder Laut passt zur Stimme", { kind: "warning", body: `Diese Zeichen kennt deine NOVA-Stimme nicht und lässt sie weg: ${saved.unknown.join(" ")}` });
      if (saved.note) notify("Gespeichert, ohne Lautschrift", { kind: "info", body: saved.note });
      if (!entry) {
        setWord("");
        setRespelling("");
        setContext("");
        setIpa(null);
        setLearned(null);
        setHeard(null);
      }
      onDone?.();
    },
    onError: (error) => notifyError("Das ließ sich nicht speichern", error),
  });
  const listen = useMutation({
    mutationFn: () => callNative<Heard>("pronunciation_listen"),
    onSuccess: setHeard,
    onError: (error) => notifyError("Vorsprechen hat nicht geklappt", error),
  });

  const changeSound = (next: { respelling?: string; language?: "de" | "en" }) => {
    if (next.respelling !== undefined) setRespelling(next.respelling);
    if (next.language !== undefined) setLanguage(next.language);
    setIpa(null);
  };
  const pick = (candidate: Heard["candidates"][number], from: Heard) => {
    if (!word.trim()) setWord(from.heard);
    setLanguage(candidate.language);
    setRespelling((now) => now || from.heard);
    setIpa(candidate.ipa);
    setLearned({ heard: from.heard });
    setHeard(null);
  };
  const hear = async (text: string, lang: "de" | "en", spelled: string | null, sound: string | null) => {
    if (!text.trim() || playing) return;
    setPlaying(true);
    await preview(text.trim(), lang, spelled, sound);
    setPlaying(false);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate({
      id: entry?.id ?? null,
      word: word.trim(),
      language,
      respelling: blank(respelling),
      ipa: ipa?.trim() ? ipa.trim() : null,
      context: blank(context),
      source: learned ? "voice" : entry ? entry.source : "typed",
      heard: learned?.heard || null,
    });
  };

  return (
    // Typing, listening and previews change nothing yet: only saving counts as a change in Settings.
    <form onSubmit={submit} data-no-record className="space-y-3 py-3.5 first:pt-0 last:pb-0" aria-label={entry ? `${entry.word} bearbeiten` : "Neues Wort"}>
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="space-y-1">
          <span className="text-[12px] font-medium text-fg-muted">Wort oder Name, wie es geschrieben wird</span>
          <input id={`${id}-word`} value={word} maxLength={60} onChange={(e) => setWord(e.target.value)} placeholder="z. B. Willow Ziraptor" className={cn(FIELD, "w-full")} />
        </label>
        <label className="space-y-1">
          <span className="text-[12px] font-medium text-fg-muted">So klingt es</span>
          <input value={respelling} maxLength={120} onChange={(e) => changeSound({ respelling: e.target.value })} placeholder="z. B. Willo Sie-rap-tor" className={cn(FIELD, "w-full")} />
        </label>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <SegmentedControl label="Sprache der Aussprache" value={language} options={LANGUAGES} onChange={(next) => changeSound({ language: next })} />
        <input value={context} maxLength={200} onChange={(e) => setContext(e.target.value)} placeholder="Zusammenhang (optional), z. B. Name meiner Katze" aria-label="Zusammenhang" className={cn(FIELD, "min-w-0 flex-1")} />
      </div>
      <details className="group">
        <summary className="cursor-pointer text-[12px] text-fg-muted hover:text-fg">Lautschrift (für Fortgeschrittene)</summary>
        <div className="mt-2 space-y-1">
          <input value={ipa ?? ""} onChange={(e) => setIpa(e.target.value || null)} placeholder="Leer: aus „So klingt es“ gemacht" aria-label="Lautschrift (IPA)" className={cn(FIELD, "w-full font-mono")} />
          <p className="text-[11.5px] text-fg-subtle">IPA mit den Zeichen von eSpeak NG, z. B. vˈɪloː. Betonung mit ˈ vor der Silbe. NOVAs eigene Stimmen nutzen sie; Windows- und Online-Stimmen bekommen „So klingt es“.</p>
        </div>
      </details>
      {learned && (
        <p className="text-[12px] text-fg-muted">
          Vorgesprochen: NOVA hat „{learned.heard}“ verstanden. <span className="text-fg-subtle">Die Lautschrift stammt daraus, wie die Offline-Erkennung das Wort gehört hat, nicht aus einer Lautanalyse deiner Stimme.</span>
        </p>
      )}
      {heard && (
        <div className="rounded-xl border border-line bg-white/[0.03] p-3" aria-label="Vorschläge">
          <p className="text-[12.5px] text-fg">
            NOVA hat „<span className="font-medium">{heard.heard}</span>“ verstanden. Welche Aussprache passt?
          </p>
          <p className="mt-1 text-[11.5px] leading-relaxed text-fg-subtle">
            Ehrlich gesagt: NOVA leitet die Aussprache daraus ab, wie seine Offline-Erkennung das Wort gehört hat, nicht aus einer Lautanalyse deiner Stimme. Hör dir die Vorschläge an und pass „So klingt es“ an, bis es stimmt.
          </p>
          {heard.candidates.length === 0 && <p className="mt-2 text-[12px] text-warning">{heard.note ?? "Keine Vorschläge."}</p>}
          <ul className="mt-2 space-y-1.5">
            {heard.candidates.map((candidate) => (
              <li key={candidate.language} className="flex items-center gap-2">
                <IconButton label={`${LANGUAGE_NAME[candidate.language]} anhören`} size="sm" disabled={playing} onClick={() => void hear(word || heard.heard, candidate.language, null, candidate.ipa)}>
                  <Play size={13} aria-hidden />
                </IconButton>
                <span className="w-16 shrink-0 text-[12px] text-fg-muted">{LANGUAGE_NAME[candidate.language]}</span>
                <code className="min-w-0 flex-1 truncate font-mono text-[12.5px] text-fg">{candidate.ipa}</code>
                <Button size="sm" variant="secondary" icon={<Check size={13} aria-hidden />} onClick={() => pick(candidate, heard)}>
                  Übernehmen
                </Button>
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="flex flex-wrap items-center justify-end gap-2">
        {!entry && (
          <Button size="sm" variant="ghost" icon={<Mic size={13} aria-hidden />} disabled={listen.isPending} onClick={() => listen.mutate()} data-setting="Vorsprechen">
            {listen.isPending ? "Sag jetzt das Wort …" : "Vorsprechen"}
          </Button>
        )}
        <Button size="sm" variant="ghost" icon={<Play size={13} aria-hidden />} disabled={!word.trim() || playing} onClick={() => void hear(word, language, blank(respelling), ipa?.trim() || null)}>
          Anhören
        </Button>
        {onDone && (
          <Button size="sm" variant="ghost" onClick={onDone}>
            Abbrechen
          </Button>
        )}
        <Button size="sm" variant="primary" type="submit" data-records disabled={!word.trim() || save.isPending} icon={entry ? <Check size={13} aria-hidden /> : <Plus size={13} aria-hidden />}>
          {entry ? "Speichern" : "Hinzufügen"}
        </Button>
      </div>
    </form>
  );
}

function EntryRow({ entry, onDelete }: { entry: PronunciationEntry; onDelete: (entry: PronunciationEntry) => void }) {
  const [editing, setEditing] = useState(false);
  const [playing, setPlaying] = useState(false);
  if (editing) return <EntryForm entry={entry} onDone={() => setEditing(false)} />;
  const play = async () => {
    setPlaying(true);
    await preview(entry.word, entry.language, entry.respelling, entry.ipa || null);
    setPlaying(false);
  };
  return (
    <li className="flex items-start gap-3 py-3 first:pt-0 last:pb-0">
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-center gap-2 text-[13px] font-medium text-fg">
          {entry.word}
          <Badge>{LANGUAGE_NAME[entry.language]}</Badge>
          {entry.source === "voice" && <Badge>vorgesprochen</Badge>}
        </p>
        <p className="mt-0.5 text-[12px] text-fg-muted">
          {entry.respelling ? <>klingt wie „{entry.respelling}“</> : "ohne Umschreibung"}
          {entry.ipa && <code className="ml-2 font-mono text-[12px] text-fg-subtle">/{entry.ipa}/</code>}
        </p>
        {entry.context && <p className="text-[11.5px] text-fg-subtle">{entry.context}</p>}
      </div>
      <div className="flex shrink-0 items-center gap-1">
        <IconButton label={`${entry.word} anhören`} size="sm" disabled={playing} onClick={() => void play()}>
          <Play size={14} aria-hidden />
        </IconButton>
        <IconButton label={`${entry.word} bearbeiten`} size="sm" onClick={() => setEditing(true)}>
          <Pencil size={14} aria-hidden />
        </IconButton>
        <IconButton label={`${entry.word} löschen`} size="sm" onClick={() => onDelete(entry)}>
          <Trash2 size={14} aria-hidden />
        </IconButton>
      </div>
    </li>
  );
}

/** Settings → Aussprache: how NOVA says names, English terms and made-up words. */
export function PronunciationSettings() {
  const client = useQueryClient();
  const { data: entries } = useQuery({ queryKey: PRONUNCIATION_KEY, queryFn: () => callNative<PronunciationEntry[]>("pronunciation_list"), enabled: isDesktop() });
  const [deleting, setDeleting] = useState<PronunciationEntry | null>(null);
  const remove = useMutation({
    mutationFn: (id: string) => callNative("pronunciation_delete", { id }),
    onSuccess: () => void client.invalidateQueries({ queryKey: PRONUNCIATION_KEY }),
    onError: (error) => notifyError("Das ließ sich nicht löschen", error),
  });
  // NOVA AI adds words too.
  useEffect(() => {
    if (!isDesktop()) return;
    let stop: (() => void) | undefined;
    let gone = false;
    listenTo(PRONUNCIATION_CHANGED, () => void client.invalidateQueries({ queryKey: PRONUNCIATION_KEY }))
      .then((unlisten) => (gone ? unlisten() : (stop = unlisten)))
      .catch(() => {});
    return () => {
      gone = true;
      stop?.();
    };
  }, [client]);

  const title = "Aussprache";
  const description = "Wie NOVA Namen, englische Begriffe und Fantasienamen ausspricht. Die Schreibweise bleibt überall, wie sie ist; nur die Stimme sagt es anders.";
  if (!isDesktop()) {
    return (
      <SettingsSection id="pronunciation" title={title} description={description} icon={Speech}>
        <SettingsNotice>Das gibt es in der NOVA-Desktop-App.</SettingsNotice>
      </SettingsSection>
    );
  }

  return (
    <SettingsSection id="pronunciation" title={title} description={description} icon={Speech}>
      <SettingCard
        title="Neues Wort"
        icon={Plus}
        description="Schreib, wie es klingt, oder sprich es vor: NOVA nimmt dann bis zu vier Sekunden auf, erkennt das Wort offline und schlägt eine Aussprache vor. Die Aufnahme wird sofort verworfen."
      >
        <div data-setting="Neues Wort">
          <EntryForm />
        </div>
      </SettingCard>

      <SettingCard title="Dein Wörterbuch" icon={BookA} description={entries?.length ? `${entries.length} ${entries.length === 1 ? "Eintrag" : "Einträge"}. NOVA AI kennt sie auch: „Wie hatte ich dieses Wort ausgesprochen?“` : undefined}>
        <div data-setting="Dein Wörterbuch">
          {!entries || entries.length === 0 ? (
            <p className="py-1 text-[12.5px] text-fg-subtle">Noch keine Wörter. Oben eins hinzufügen, oder NOVA sagen: „Sprich Nyx wie Nüx aus.“</p>
          ) : (
            <ul className="divide-y divide-line">
              {entries.map((entry) => (
                <EntryRow key={entry.id} entry={entry} onDelete={setDeleting} />
              ))}
            </ul>
          )}
        </div>
      </SettingCard>

      <ConfirmDialog
        open={deleting !== null}
        title={`„${deleting?.word ?? ""}“ löschen?`}
        description="NOVA spricht das Wort dann wieder nach den üblichen Regeln aus."
        confirmLabel="Löschen"
        cancelLabel="Abbrechen"
        danger
        onClose={() => setDeleting(null)}
        onConfirm={() => deleting && remove.mutate(deleting.id)}
      />
    </SettingsSection>
  );
}
