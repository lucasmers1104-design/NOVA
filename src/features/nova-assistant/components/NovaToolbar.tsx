import { Check, History, Mic, ShieldCheck, ShieldHalf, TriangleAlert, Volume2, Zap } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { type ReactNode, useState } from "react";
import { Button } from "@/components/ui/Button";
import { cn } from "@/lib/cn";
import type { AgentPrefs } from "../types";

interface ChipProps {
  on?: boolean;
  danger?: boolean;
  label: string;
  title: string;
  icon: ReactNode;
  onClick: () => void;
}

function Chip({ on, danger, label, title, icon, onClick }: ChipProps) {
  return (
    <button
      type="button"
      aria-pressed={on}
      title={title}
      onClick={onClick}
      className={cn(
        "flex h-7 min-w-0 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors",
        on && danger && "bg-warning/20 text-warning ring-1 ring-warning/40",
        on && !danger && "accent-soft text-accent-text",
        !on && "bg-white/[0.045] text-fg-muted hover:bg-white/[0.09] hover:text-fg",
      )}
    >
      {icon}
      {label}
    </button>
  );
}

export type ApprovalMode = "manual" | "balanced" | "auto";

/** How NOVA asks before it acts, from the saved switches (auto mode wins). */
export function approvalMode(prefs: Pick<AgentPrefs, "autoMode" | "balanced"> | null): ApprovalMode {
  if (prefs?.autoMode) return "auto";
  return prefs?.balanced ? "balanced" : "manual";
}

/** What to save for a mode. Auto leaves `balanced` alone, so turning auto off returns to it. */
export function approvalPatch(mode: ApprovalMode): Partial<AgentPrefs> {
  if (mode === "auto") return { autoMode: true };
  return { autoMode: false, balanced: mode === "balanced" };
}

const MODES: { mode: ApprovalMode; de: [string, string]; en: [string, string] }[] = [
  { mode: "manual", de: ["Manuell", "Fragt vor allem, was etwas am PC tut."], en: ["Manual", "Asks before anything that does something on the PC."] },
  {
    mode: "balanced",
    de: ["Ausgewogen", "Schaut, liest und legt an, ohne zu fragen. Fragt bei Wichtigem: senden, löschen, beenden, tippen, herunterfahren, PowerShell."],
    en: ["Balanced", "Looks, reads and creates without asking. Asks about what matters: sending, deleting, ending, typing, shutting down, PowerShell."],
  },
  { mode: "auto", de: ["Auto", "Fragt nie (PowerShell ausgenommen). Auf eigenes Risiko."], en: ["Auto", "Never asks (except PowerShell). At your own risk."] },
];

interface NovaToolbarProps {
  prefs: AgentPrefs | null;
  german: boolean;
  onPrefs: (patch: Partial<AgentPrefs>) => void;
  onHistory: () => void;
}

/** What people switch while talking to NOVA, one click away. */
export function NovaToolbar({ prefs, german, onPrefs, onHistory }: NovaToolbarProps) {
  const [asking, setAsking] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const mode = approvalMode(prefs);
  const auto = mode === "auto";
  const label = (MODES.find((m) => m.mode === mode) ?? MODES[0]!)[german ? "de" : "en"][0];
  const pick = (next: ApprovalMode) => {
    setChoosing(false);
    if (next === mode) return;
    // Auto only after the warning below.
    if (next === "auto") setAsking(true);
    else onPrefs(approvalPatch(next));
  };
  return (
    <div className="shrink-0 px-3 pb-1.5">
      <div role="toolbar" aria-label={german ? "Schnellzugriff" : "Quick settings"} className="flex items-center gap-1.5">
        <Chip
          on={mode !== "manual"}
          danger={auto}
          label={label}
          title={german ? `Freigaben: ${label}. Klicken zum Umschalten.` : `Approvals: ${label}. Click to switch.`}
          icon={auto ? <Zap size={13} aria-hidden /> : mode === "balanced" ? <ShieldHalf size={13} aria-hidden /> : <ShieldCheck size={13} aria-hidden />}
          onClick={() => {
            setAsking(false);
            setChoosing((now) => !now);
          }}
        />
        <Chip
          on={prefs?.speakReplies}
          label={german ? "Vorlesen" : "Read aloud"}
          title={german ? "NOVA liest auch getippte Antworten vor" : "NOVA also reads replies to typed messages aloud"}
          icon={<Volume2 size={13} aria-hidden />}
          onClick={() => onPrefs({ speakReplies: !prefs?.speakReplies })}
        />
        <Chip
          on={prefs?.keepListening}
          label={german ? "Weiterhören" : "Keep listening"}
          title={german ? "Nach einer gesprochenen Antwort geht das Mikro wieder auf" : "The microphone opens again after a spoken reply"}
          icon={<Mic size={13} aria-hidden />}
          onClick={() => onPrefs({ keepListening: !prefs?.keepListening })}
        />
        <span className="flex-1" />
        <Chip label={german ? "Verlauf" : "History"} title={german ? "Was NOVA getan hat" : "What NOVA did"} icon={<History size={13} aria-hidden />} onClick={onHistory} />
      </div>
      <AnimatePresence initial={false}>
        {choosing && (
          <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }} exit={{ height: 0, opacity: 0 }} transition={{ duration: 0.16 }} className="overflow-hidden">
            <div role="radiogroup" aria-label={german ? "Wann NOVA fragt" : "When NOVA asks"} className="mt-1.5 space-y-1 rounded-[12px] border border-line bg-white/[0.035] p-1.5">
              {MODES.map((option) => {
                const [name, hint] = option[german ? "de" : "en"];
                const selected = option.mode === mode;
                return (
                  <button
                    key={option.mode}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    onClick={() => pick(option.mode)}
                    className={cn("flex w-full items-start gap-2 rounded-[9px] px-2 py-1.5 text-left transition-colors", selected ? "accent-soft" : "hover:bg-white/[0.06]")}
                  >
                    <span className="mt-[2px] w-3.5 shrink-0">{selected && <Check size={13} className="text-accent-text" aria-hidden />}</span>
                    <span className="min-w-0">
                      <span className={cn("block text-[12px] font-medium", option.mode === "auto" ? "text-warning" : "text-fg")}>{name}</span>
                      <span className="block text-[11px] leading-snug text-fg-muted">{hint}</span>
                    </span>
                  </button>
                );
              })}
            </div>
          </motion.div>
        )}
        {asking && !auto && (
          <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }} exit={{ height: 0, opacity: 0 }} transition={{ duration: 0.16 }} className="overflow-hidden">
            <div role="alertdialog" aria-label={german ? "Auto-Modus einschalten?" : "Turn on auto mode?"} className="mt-1.5 rounded-[12px] border border-warning/35 bg-warning/[0.07] p-2.5">
              <p className="flex items-start gap-2 text-[11.5px] leading-snug text-fg-muted">
                <TriangleAlert size={13} className="mt-[1px] shrink-0 text-warning" aria-hidden />
                {german
                  ? "NOVA löscht, beendet und klickt dann, ohne zu fragen. Ein falsch verstandener Satz kann echten Schaden anrichten. Auf eigenes Risiko."
                  : "NOVA then deletes, ends programs and clicks without asking. A misheard sentence can do real damage. At your own risk."}
              </p>
              <div className="mt-2 flex gap-1.5">
                <Button
                  size="sm"
                  variant="danger"
                  onClick={() => {
                    setAsking(false);
                    onPrefs(approvalPatch("auto"));
                  }}
                >
                  {german ? "Auf eigenes Risiko einschalten" : "Turn on at my own risk"}
                </Button>
                {/* Focus on the safe answer. */}
                <Button size="sm" variant="ghost" autoFocus onClick={() => setAsking(false)}>
                  {german ? "Abbrechen" : "Cancel"}
                </Button>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
