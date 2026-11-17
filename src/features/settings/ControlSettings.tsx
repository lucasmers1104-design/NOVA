import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Gamepad2, Hand, MousePointerClick, Octagon } from "lucide-react";
import { SettingCard, SettingLine, SliderRow } from "@/components/settings-kit";
import { Button } from "@/components/ui/Button";
import { Switch } from "@/components/ui/Switch";
import { notifyError } from "@/features/notifications/store";
import { callNative, isDesktop } from "@/lib/native";
import { PrivacyNote, SettingsNotice, SettingsSection } from "./SettingsLayout";

/** Mirrors `ControlView` in src-tauri/src/control/mod.rs. */
export interface ControlView {
  prefs: { games: boolean; gameMinutes: number };
  minecraft: { installed: boolean; running: boolean; sensitivity: number; fov: number; notes: string };
  inControl: boolean;
}

export const CONTROL_KEY = ["control"];

/** One line about Minecraft as NOVA finds it. */
export function minecraftLine(minecraft: ControlView["minecraft"]): string {
  if (!minecraft.installed) return "Keine Minecraft-Einstellungen gefunden (Java Edition, %APPDATA%\\.minecraft). NOVA nimmt die Standardtasten an.";
  const sensitivity = Math.round(minecraft.sensitivity * 200);
  const parts = [`Empfindlichkeit ${sensitivity} %`, `Sichtfeld ${Math.round(minecraft.fov)}°`, minecraft.running ? "läuft gerade" : "nicht gestartet"];
  return `Java Edition gefunden: ${parts.join(" · ")}.${minecraft.notes ? ` ${minecraft.notes}.` : ""}`;
}

/** Settings → Steuerung: NOVA shows where to click, clicks for the user and plays Minecraft. */
export function ControlSettings() {
  const client = useQueryClient();
  const { data: view } = useQuery({ queryKey: CONTROL_KEY, queryFn: () => callNative<ControlView>("control_status"), enabled: isDesktop(), refetchInterval: 5_000 });
  const configure = useMutation({
    mutationFn: (update: { games?: boolean; gameMinutes?: number }) => callNative<ControlView>("control_configure", update),
    onSuccess: (data) => client.setQueryData(CONTROL_KEY, data),
    onError: (error) => notifyError("Das ließ sich nicht speichern", error),
  });
  const stop = useMutation({ mutationFn: () => callNative<void>("control_stop"), onSuccess: () => void client.invalidateQueries({ queryKey: CONTROL_KEY }) });

  const title = "Steuerung";
  const description = "NOVA zeigt dir, wo du klicken musst, klickt auf Wunsch selbst und spielt Minecraft für dich, sichtbar und jederzeit abbrechbar.";
  if (!isDesktop()) {
    return (
      <SettingsSection id="control" title={title} description={description} icon={MousePointerClick}>
        <SettingsNotice>Das gibt es in der NOVA-Desktop-App.</SettingsNotice>
      </SettingsSection>
    );
  }
  if (!view) return null;

  return (
    <SettingsSection id="control" title={title} description={description} icon={MousePointerClick}>
      <SettingCard title="Zeigen und klicken" icon={Hand}>
        <SettingLine
          label="Zeig mir, wo ich klicken muss"
          description="NOVA schaut auf den Bildschirm und markiert die Stelle mit einem roten Kreis, einem Pfeil und einem kurzen Hinweis. Du klickst selbst; danach zeigt NOVA den nächsten Schritt. Esc beendet die Anleitung."
        >
          <MousePointerClick size={16} className="text-fg-subtle" aria-hidden />
        </SettingLine>
        <SettingLine
          label="Klick das für mich an"
          description="Nur wenn du es sagst. NOVA fragt vorher wie bei allem, was etwas verändert (außer im Auto-Modus), zeigt die Stelle, bewegt die Maus sichtbar und gibt sie danach zurück. Nicht in Terminals, nicht in NOVA selbst und nicht in Spielen mit Anti-Cheat."
        >
          <Hand size={16} className="text-fg-subtle" aria-hidden />
        </SettingLine>
        <SettingLine
          label="Stoppen"
          description="Solange NOVA Maus und Tastatur hat, steht oben „NOVA steuert“. Bewegst du selbst die Maus, klickst oder drückst eine Taste, hört NOVA sofort auf. Auch „Stopp“ im NOVA-Fenster oder „NOVA, stopp“ beendet alles."
        >
          {view.inControl ? (
            <Button size="sm" variant="secondary" icon={<Octagon size={13} aria-hidden />} disabled={stop.isPending} onClick={() => stop.mutate()}>
              Jetzt stoppen
            </Button>
          ) : (
            <Octagon size={16} className="text-fg-subtle" aria-hidden />
          )}
        </SettingLine>
      </SettingCard>

      <SettingCard title="Spiele steuern" icon={Gamepad2} description="„NOVA, fäll den Baum vor mir“, „lauf nach vorne“, „öffne mein Inventar“: NOVA spielt mit Tastatur und Maus wie eine Person am PC, ohne Mods und ohne Cheats. Zuerst Minecraft: Java Edition.">
        <SettingLine
          label="Spiele steuern"
          description={view.prefs.games ? "An. NOVA steuert Minecraft, wenn du darum bittest, ohne jedes Mal zu fragen." : "Aus. NOVA steuert keine Spiele."}
        >
          <Switch label="Spiele steuern" checked={view.prefs.games} disabled={configure.isPending} onChange={(games) => configure.mutate({ games })} />
        </SettingLine>
        <SliderRow
          label="Höchstens pro Auftrag"
          description="So lange darf ein Auftrag wie „fäll alle Bäume hier“ laufen. Danach hört NOVA auf und sagt, wie weit sie gekommen ist."
          value={view.prefs.gameMinutes}
          min={1}
          max={30}
          step={1}
          defaultValue={10}
          format={(v) => `${v} min`}
          disabled={!view.prefs.games}
          onChange={(gameMinutes) => configure.mutate({ gameMinutes })}
        />
        <SettingLine label="Minecraft" description={minecraftLine(view.minecraft)}>
          <Gamepad2 size={16} className="text-fg-subtle" aria-hidden />
        </SettingLine>
      </SettingCard>
      <PrivacyNote>
        Auf fremden Servern können Automatisierungen gegen die Regeln sein; NOVA fragt dort nach. Spiele mit Anti-Cheat (Fortnite, Valorant, CS2 …) steuert NOVA nie. Im exklusiven Vollbild sieht man die Markierungen von NOVA eventuell nicht: „Randloses Fenster“ oder Fenstermodus funktioniert am besten. Bildschirmfotos gehen an deinen KI-Anbieter und werden nicht gespeichert.
      </PrivacyNote>
    </SettingsSection>
  );
}
