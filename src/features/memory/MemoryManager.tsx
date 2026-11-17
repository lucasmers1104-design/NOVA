import { listen } from "@tauri-apps/api/event";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Brain, Check, Pencil, Pin, PinOff, Plus, Search, Trash2, X } from "lucide-react";
import { type FormEvent, useDeferredValue, useEffect, useState } from "react";
import { Badge } from "@/components/ui/Badge";
import { Button, IconButton } from "@/components/ui/Button";
import { ConfirmDialog } from "@/components/ui/ConfirmDialog";
import { Switch } from "@/components/ui/Switch";
import { agentStatus, configureAgent } from "@/features/nova-assistant/api";
import type { AgentStatus } from "@/features/nova-assistant/types";
import { notifyError } from "@/features/notifications/store";
import { FIELD, PrivacyNote, SettingsNotice, SettingsSection } from "@/features/settings/SettingsLayout";
import { cn } from "@/lib/cn";
import { callNative, isDesktop } from "@/lib/native";

/** Mirrors `Memory` in src-tauri/src/agent/memory/store.rs. */
export interface Memory {
  id: string;
  text: string;
  kind: MemoryKind;
  projectId: string | null;
  projectName: string | null;
  pinned: boolean;
  source: "chat" | "manual";
  createdAt: number;
  updatedAt: number;
  usedAt: number | null;
  uses: number;
}

export type MemoryKind = "preference" | "idea" | "decision" | "feature" | "task" | "project" | "fact";

/** In the order the pickers offer them. */
export const KIND_LABELS: Record<MemoryKind, string> = {
  fact: "Fakt",
  preference: "Vorliebe",
  idea: "Idee",
  feature: "Funktionswunsch",
  decision: "Entscheidung",
  task: "Offene Aufgabe",
  project: "Projektinfo",
};
const KINDS = Object.keys(KIND_LABELS) as MemoryKind[];

/** `store::MOST` and `store::LONGEST`. */
export const MOST_MEMORIES = 2000;
const LONGEST = 600;

interface Project {
  id: string;
  name: string;
  archived: boolean;
}

export const MEMORY_KEY = ["memory"] as const;
const PROJECTS_KEY = ["memory", "projects"] as const;
const AGENT_KEY = ["memory", "agent"] as const;
/** NOVA changed something from a conversation (agent/memory/mod.rs). */
const CHANGED_EVENT = "automation://changed";

/** Pinned first, then the most recently changed: the order the backend lists them in. */
export function filterMemories(memories: Memory[], projectId: string, kind: string): Memory[] {
  return memories.filter((m) => (projectId === "" ? true : projectId === "none" ? m.projectId === null : m.projectId === projectId) && (kind === "" || m.kind === kind));
}

function dateText(millis: number): string {
  return new Date(millis).toLocaleDateString("de-DE", { day: "numeric", month: "short", year: "numeric" });
}

function KindSelect({ value, onChange, label, all }: { value: string; onChange: (kind: string) => void; label: string; all?: boolean }) {
  return (
    <select aria-label={label} value={value} onChange={(event) => onChange(event.target.value)} className={cn(FIELD, "w-40")}>
      {all && <option value="">Alle Arten</option>}
      {KINDS.map((kind) => (
        <option key={kind} value={kind}>
          {KIND_LABELS[kind]}
        </option>
      ))}
    </select>
  );
}

function ProjectSelect({ value, onChange, label, projects, all }: { value: string; onChange: (id: string) => void; label: string; projects: Project[]; all?: boolean }) {
  return (
    <select aria-label={label} value={value} onChange={(event) => onChange(event.target.value)} className={cn(FIELD, "w-40")}>
      {all && <option value="">Alle Projekte</option>}
      <option value={all ? "none" : ""}>Kein Projekt</option>
      {projects.map((project) => (
        <option key={project.id} value={project.id}>
          {project.name}
        </option>
      ))}
    </select>
  );
}

const TEXTAREA = "min-h-[64px] w-full resize-y rounded-control border border-line bg-black/25 px-3 py-2 text-[13px] leading-snug text-fg outline-none select-text placeholder:text-fg-subtle focus:border-accent-text/70";

function MemoryRow({ memory, projects, onDelete }: { memory: Memory; projects: Project[]; onDelete: (memory: Memory) => void }) {
  const client = useQueryClient();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(memory.text);
  const [kind, setKind] = useState<string>(memory.kind);
  const [projectId, setProjectId] = useState(memory.projectId ?? "");

  const update = useMutation({
    mutationFn: (fields: { text?: string; kind?: string; projectId?: string; pinned?: boolean }) => callNative<Memory>("memory_update", { id: memory.id, ...fields }),
    onSuccess: () => {
      setEditing(false);
      void client.invalidateQueries({ queryKey: MEMORY_KEY });
    },
    onError: (error) => notifyError("Das ließ sich nicht speichern", error),
  });

  const startEditing = () => {
    setText(memory.text);
    setKind(memory.kind);
    setProjectId(memory.projectId ?? "");
    setEditing(true);
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    if (text.trim()) update.mutate({ text, kind, projectId });
  };

  if (editing) {
    return (
      <li className="rounded-[12px] border border-accent/30 bg-white/[0.035] p-3">
        <form onSubmit={save} className="space-y-2">
          <textarea value={text} onChange={(event) => setText(event.target.value)} maxLength={LONGEST} aria-label="Erinnerung bearbeiten" className={TEXTAREA} autoFocus />
          <div className="flex flex-wrap items-center gap-2">
            <KindSelect value={kind} onChange={setKind} label="Art" />
            <ProjectSelect value={projectId} onChange={setProjectId} label="Projekt" projects={projects} />
            <span className="flex-1" />
            <Button size="sm" variant="ghost" icon={<X size={13} aria-hidden />} onClick={() => setEditing(false)}>
              Abbrechen
            </Button>
            <Button size="sm" variant="primary" type="submit" icon={<Check size={13} aria-hidden />} disabled={!text.trim() || update.isPending}>
              Speichern
            </Button>
          </div>
        </form>
      </li>
    );
  }

  return (
    <li className="group flex items-start gap-2 rounded-[12px] border border-line bg-white/[0.025] p-3">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] leading-snug text-fg select-text">{memory.text}</p>
        <div className="mt-1.5 flex flex-wrap items-center gap-1.5 text-[11.5px] text-fg-muted">
          <Badge tone={memory.kind === "preference" ? "accent" : "neutral"} className="h-5 px-2 text-[11px]">
            {KIND_LABELS[memory.kind] ?? memory.kind}
          </Badge>
          {memory.projectName && <span className="rounded-full bg-white/[0.055] px-2 py-0.5">{memory.projectName}</span>}
          <span>{dateText(memory.updatedAt)}</span>
          {memory.source === "manual" && <span>· von dir eingetragen</span>}
          {memory.pinned && <span className="text-accent-text">· immer im Blick</span>}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-0.5">
        <IconButton label={memory.pinned ? "Nicht mehr anheften" : "Anheften"} size="sm" disabled={update.isPending} onClick={() => update.mutate({ pinned: !memory.pinned })}>
          {memory.pinned ? <PinOff size={14} aria-hidden /> : <Pin size={14} aria-hidden />}
        </IconButton>
        <IconButton label="Bearbeiten" size="sm" onClick={startEditing}>
          <Pencil size={14} aria-hidden />
        </IconButton>
        <IconButton label="Löschen" size="sm" onClick={() => onDelete(memory)}>
          <Trash2 size={14} aria-hidden />
        </IconButton>
      </div>
    </li>
  );
}

/**
 * Everything NOVA remembers: search it, sort it by project and kind, correct it, pin it,
 * delete it, add something, or turn the memory off. On the Routines page and in Settings.
 */
export function MemoryManager() {
  const client = useQueryClient();
  const memories = useQuery({ queryKey: MEMORY_KEY, queryFn: () => callNative<Memory[]>("memory_list") });
  const projects = useQuery({ queryKey: PROJECTS_KEY, queryFn: async () => (await callNative<{ projects: Project[] }>("productivity_load")).projects });
  const agent = useQuery({ queryKey: AGENT_KEY, queryFn: agentStatus });

  const [query, setQuery] = useState("");
  const [projectFilter, setProjectFilter] = useState("");
  const [kindFilter, setKindFilter] = useState("");
  const [text, setText] = useState("");
  const [kind, setKind] = useState<string>("fact");
  const [projectId, setProjectId] = useState("");
  const [deleting, setDeleting] = useState<Memory | null>(null);
  const searched = useDeferredValue(query.trim());

  // NOVA saves memories from a conversation in another window.
  useEffect(() => {
    if (!isDesktop()) return;
    const stop = listen(CHANGED_EVENT, () => void client.invalidateQueries({ queryKey: MEMORY_KEY }));
    return () => void stop.then((unlisten) => unlisten());
  }, [client]);

  const search = useQuery({
    queryKey: [...MEMORY_KEY, "search", searched, projectFilter, kindFilter],
    queryFn: () => callNative<Memory[]>("memory_search", { query: searched, projectId: projectFilter === "none" ? null : projectFilter || null, kind: kindFilter || null }),
    enabled: searched !== "",
  });

  const add = useMutation({
    mutationFn: () => callNative<Memory>("memory_add", { text, kind, projectId: projectId || null, pinned: false }),
    onSuccess: () => {
      setText("");
      void client.invalidateQueries({ queryKey: MEMORY_KEY });
    },
    onError: (error) => notifyError("Das ließ sich nicht merken", error),
  });
  const remove = useMutation({
    mutationFn: (id: string) => callNative<void>("memory_delete", { id }),
    onSuccess: () => void client.invalidateQueries({ queryKey: MEMORY_KEY }),
    onError: (error) => notifyError("Das ließ sich nicht löschen", error),
  });
  const setMemory = useMutation({
    // Fresh: auto mode or the voice may have changed in NOVA's window since this page asked.
    mutationFn: async (memory: boolean) => configureAgent({ ...(await agentStatus()).prefs, memory }),
    onSuccess: (status: AgentStatus) => client.setQueryData(AGENT_KEY, status),
    onError: (error) => notifyError("Das ließ sich nicht umschalten", error),
  });

  const all = memories.data ?? [];
  const projectList = (projects.data ?? []).filter((project) => !project.archived || all.some((m) => m.projectId === project.id));
  // Searching ranks by fit (memory_search, also project-filtered there); otherwise pinned and newest first.
  const shown = searched ? (search.data ?? []).filter((m) => projectFilter !== "none" || m.projectId === null) : filterMemories(all, projectFilter, kindFilter);
  const memoryOn = agent.data?.prefs.memory ?? true;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (text.trim()) add.mutate();
  };

  return (
    <div className="space-y-3">
      <div data-setting="NOVA merkt sich Dinge" className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-fg">NOVA merkt sich Dinge</p>
          <p className="text-[12px] leading-snug text-fg-muted">
            {memoryOn ? "Wünsche, Ideen, Entscheidungen und Projektinfos aus euren Gesprächen. Angeheftetes und Vorlieben kennt NOVA in jedem Gespräch, den Rest holt es hervor, wenn er passt." : "Aus. NOVA merkt sich nichts Neues, und was hier steht, nutzt es nicht."}
          </p>
        </div>
        <span className="shrink-0 text-[12px] text-fg-muted tabular-nums">
          {all.length} von {MOST_MEMORIES}
        </span>
        <Switch label="NOVA merkt sich Dinge" checked={memoryOn} disabled={!agent.data || setMemory.isPending} onChange={(on) => setMemory.mutate(on)} />
      </div>

      <form data-setting="Etwas hinzufügen" onSubmit={submit} className="space-y-2">
        <textarea
          value={text}
          onChange={(event) => setText(event.target.value)}
          maxLength={LONGEST}
          rows={2}
          placeholder="Etwas hinzufügen, z. B. „Im Minecraft-Projekt spielen wir auf Version 1.21“"
          aria-label="Etwas, das NOVA sich merken soll"
          className={TEXTAREA}
        />
        <div className="flex flex-wrap items-center gap-2">
          <KindSelect value={kind} onChange={setKind} label="Art der neuen Erinnerung" />
          <ProjectSelect value={projectId} onChange={setProjectId} label="Projekt der neuen Erinnerung" projects={projectList} />
          <span className="flex-1" />
          <Button size="sm" variant="secondary" type="submit" icon={<Plus size={13} aria-hidden />} disabled={!text.trim() || add.isPending}>
            Merken
          </Button>
        </div>
      </form>

      <div data-setting="Erinnerungen" className="space-y-2">
        <div className="flex flex-wrap items-center gap-2">
          <label className="relative min-w-[180px] flex-1">
            <Search size={14} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-fg-subtle" aria-hidden />
            <input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Suchen, z. B. „Minecraft“ oder „Ideen für Nova“" aria-label="Im Gedächtnis suchen" className={cn(FIELD, "w-full pl-8")} />
          </label>
          <ProjectSelect value={projectFilter} onChange={setProjectFilter} label="Nach Projekt filtern" projects={projectList} all />
          <KindSelect value={kindFilter} onChange={setKindFilter} label="Nach Art filtern" all />
        </div>

        {shown.length === 0 ? (
          <p className="rounded-[12px] border border-dashed border-line px-3.5 py-3 text-[12.5px] leading-relaxed text-fg-muted">
            {searched || projectFilter || kindFilter
              ? searched && search.isPending
                ? "Sucht …"
                : "Dazu ist nichts gespeichert."
              : "Noch nichts. Erzähl NOVA von deinen Plänen, Ideen und Projekten oder sag „Merk dir, dass …“, dann steht es hier."}
          </p>
        ) : (
          <ul className="space-y-1.5">
            {shown.map((memory) => (
              <MemoryRow key={memory.id} memory={memory} projects={projectList} onDelete={setDeleting} />
            ))}
          </ul>
        )}
      </div>

      <ConfirmDialog
        open={deleting !== null}
        title="Erinnerung löschen?"
        description={deleting ? `NOVA vergisst „${deleting.text}“. Das lässt sich nicht rückgängig machen.` : ""}
        confirmLabel="Löschen"
        cancelLabel="Abbrechen"
        danger
        onConfirm={() => deleting && remove.mutate(deleting.id)}
        onClose={() => setDeleting(null)}
      />
    </div>
  );
}

/** Settings → Gedächtnis. */
export function MemorySettings() {
  const title = "Gedächtnis";
  const description = "Was NOVA sich aus euren Gesprächen merkt, nach Projekten getrennt. Du kannst alles ansehen, korrigieren und löschen.";
  return (
    <SettingsSection id="memory" title={title} description={description} icon={Brain}>
      {isDesktop() ? (
        <>
          <section className="glass min-w-0 rounded-widget p-5">
            <MemoryManager />
          </section>
          <PrivacyNote>Alles bleibt auf diesem PC. An deinen KI-Anbieter geht nur, was NOVA für ein Gespräch braucht. Passwörter, PINs, Schlüssel und Bank- oder Kartendaten speichert NOVA nie.</PrivacyNote>
        </>
      ) : (
        <SettingsNotice>Das gibt es in der NOVA-Desktop-App.</SettingsNotice>
      )}
    </SettingsSection>
  );
}
