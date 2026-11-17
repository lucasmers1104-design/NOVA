import { router, useFocusEffect, useLocalSearchParams } from "expo-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { AppState, ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { usePower } from "../src/power";
import { countdownText, durationText, hasRelay, isPending, pathText, phaseText, powerButtons, type RemotePhase, remoteNotice } from "../src/remote-logic";
import { useCompanion } from "../src/store";
import { radius, space, themed, type TintName, useTheme } from "../src/theme";
import { Badge, Button, Card, EmptyState, goBack, IconButton, IconTile, Screen, ScreenHeader, SectionHeader, Sheet, Text, useNow } from "../src/ui";

type Asked = "wake" | "shutdown" | "restart";

const TINT: Record<RemotePhase, TintName> = { checking: "violet", online: "green", offline: "slate", waking: "amber", stopping: "amber", restarting: "amber", failed: "red" };

const QUESTION: Record<Asked, { title: string; confirm: string }> = {
  wake: { title: "PC starten?", confirm: "PC starten" },
  shutdown: { title: "PC herunterfahren?", confirm: "Herunterfahren" },
  restart: { title: "PC neu starten?", confirm: "Neu starten" },
};

/** A small figure under the state: "Läuft seit · 3 Std. 12 Min.". */
function Fact({ label, value }: { label: string; value: string }) {
  const styles = useStyles();
  return (
    <View style={styles.fact} accessible accessibilityLabel={`${label}: ${value}`}>
      <Text variant="footnote">{label}</Text>
      <Text variant="bodyStrong" numberOfLines={1}>
        {value}
      </Text>
    </View>
  );
}

export default function RemoteScreen() {
  const styles = useStyles();
  const { colors } = useTheme();
  const insets = useSafeAreaInsets();
  const params = useLocalSearchParams<{ action?: string; at?: string }>();
  const pc = useCompanion((s) => s.pc);
  const remote = useCompanion((s) => s.remote);
  const lanName = useCompanion((s) => s.status?.pcName ?? null);
  const confirmPower = useCompanion((s) => s.settings.confirmPower);
  const view = usePower((s) => s.view);
  const busy = usePower((s) => s.busy);
  const helper = usePower((s) => s.helper);
  const setActive = usePower((s) => s.setActive);
  const check = usePower((s) => s.check);
  const run = usePower((s) => s.run);
  const wake = usePower((s) => s.wake);
  const now = useNow(1000);
  const [asked, setAsked] = useState<Asked | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const handled = useRef<string | null>(null);

  // Polls the relay only while this screen is in front and the app is open (battery).
  useFocusEffect(
    useCallback(() => {
      setActive(AppState.currentState === "active");
      const subscription = AppState.addEventListener("change", (state) => setActive(state === "active"));
      return () => {
        subscription.remove();
        setActive(false);
      };
    }, [setActive]),
  );

  const refresh = useCallback(async () => {
    setRefreshing(true);
    try {
      await check();
    } finally {
      setRefreshing(false);
    }
  }, [check]);

  // From the chat: "Ist mein PC an?" checks at once; starting, shutting down and restarting
  // always ask first there, whatever the setting: a sentence can be misread.
  useEffect(() => {
    const key = params.action ? `${params.action}:${params.at ?? ""}` : null;
    if (!key || handled.current === key) return;
    handled.current = key;
    if (params.action === "status") void refresh();
    else if (params.action === "wake" || params.action === "shutdown" || params.action === "restart") setAsked(params.action);
  }, [params.action, params.at, refresh]);

  if (!pc) {
    return (
      <Screen>
        <View style={[styles.page, { paddingTop: insets.top + space.lg }]}>
          <ScreenHeader title="PC-Fernsteuerung" left={<IconButton icon="back" label="Zurück" onPress={goBack} />} />
          <EmptyState icon="power" title="Noch kein PC gekoppelt" text="Kopple zuerst deinen PC, dann kannst du ihn von hier starten und herunterfahren." action={{ label: "Koppeln", onPress: () => router.replace("/pair") }} />
        </View>
      </Screen>
    );
  }

  const notice = remoteNotice(remote);
  const buttons = powerButtons(view, remote, busy !== null, now);
  const pcName = view.pcName ?? lanName ?? pc.pcName;
  const path = pathText(view.path);
  const stopping = view.phase === "stopping" || view.phase === "restarting";
  const up = view.phase === "online" || stopping;
  const fingerprint = Boolean(remote?.needsProof);

  const ask = (action: Asked) => {
    if (action !== "wake" && !confirmPower) void run(action);
    else setAsked(action);
  };

  const confirm = () => {
    const action = asked;
    setAsked(null);
    if (action === "wake") void wake();
    else if (action) void run(action);
  };

  const facts: { label: string; value: string }[] = [];
  if (up && view.bootedAt !== null) facts.push({ label: "Läuft seit", value: durationText(now - view.bootedAt) });
  if (stopping && view.until !== null && view.until > now) facts.push({ label: view.phase === "restarting" ? "Neustart in" : "Aus in", value: countdownText(view.until, now) });
  if (view.phase === "waking" && view.since !== null) facts.push({ label: "Wartet seit", value: countdownText(now, view.since) });

  const helperNote =
    (view.phase === "offline" || view.phase === "failed" || view.phase === "waking") && hasRelay(remote) && helper
      ? !helper.configured
        ? "Kein Weck-Helfer eingerichtet: von unterwegs lässt sich dein PC nicht starten."
        : !helper.online
          ? "Dein Weck-Helfer ist gerade offline: von unterwegs kann ihn gerade niemand wecken."
          : null
      : null;

  return (
    <Screen>
      <ScrollView contentContainerStyle={[styles.page, { paddingTop: insets.top + space.lg, paddingBottom: insets.bottom + space.xxl }]}>
        <ScreenHeader title="PC-Fernsteuerung" left={<IconButton icon="back" label="Zurück" onPress={goBack} />} />

        <Card accent style={styles.status}>
          <View style={styles.statusTop}>
            <IconTile name="power" tint={TINT[view.phase]} size={52} />
            <View style={styles.fill}>
              <Text variant="title" accessibilityLiveRegion="polite">
                {phaseText(view.phase)}
              </Text>
              <Text variant="footnote" numberOfLines={2}>
                {pcName}
              </Text>
            </View>
          </View>
          {path && view.phase !== "checking" && <Badge label={path} dot={view.path === "lan" ? colors.success : colors.accent} />}
          {facts.length > 0 && (
            <View style={styles.facts}>
              {facts.map((fact) => (
                <Fact key={fact.label} label={fact.label} value={fact.value} />
              ))}
            </View>
          )}
          {view.note ? (
            <Text variant="callout" tone={view.phase === "failed" ? "danger" : "muted"} accessibilityLiveRegion="polite">
              {view.note}
            </Text>
          ) : null}
          {helperNote ? <Text variant="footnote">{helperNote}</Text> : null}
        </Card>

        {view.hint ? (
          <Card warning style={styles.block}>
            <Text variant="headline">Woran es liegen kann</Text>
            {view.hint.split("\n").map((line) => (
              <View key={line} style={styles.hintRow}>
                <Text variant="callout" tone="warning">
                  •
                </Text>
                <Text variant="callout" style={styles.fill}>
                  {line}
                </Text>
              </View>
            ))}
          </Card>
        ) : null}

        {notice ? (
          <Card warning style={styles.row}>
            <IconTile name="info" tint="amber" />
            <Text variant="callout" style={styles.fill}>
              {notice}
            </Text>
          </Card>
        ) : null}

        <SectionHeader title="Steuern" />
        <View style={styles.actions}>
          {stopping && <Button label="Abbrechen" kind="secondary" icon="x" disabled={!buttons.abort} busy={busy === "abort"} onPress={() => void run("abort")} />}
          <Button label="PC starten" icon="power" disabled={!buttons.wake} busy={busy === "wake"} onPress={() => ask("wake")} />
          <Button label="Herunterfahren" kind="danger" icon="power" disabled={!buttons.shutdown} busy={busy === "shutdown"} onPress={() => ask("shutdown")} />
          <Button label="Neu starten" kind="secondary" icon="refresh" disabled={!buttons.restart} busy={busy === "restart"} onPress={() => ask("restart")} />
          <Button label="Status aktualisieren" kind="ghost" icon="refresh" disabled={!buttons.refresh || refreshing} busy={refreshing} onPress={() => void refresh()} />
        </View>

        <View style={styles.notes}>
          {fingerprint && <Text variant="footnote">Herunterfahren und Neustart bestätigst du mit deinem Fingerabdruck.</Text>}
          <Text variant="footnote">„PC starten“ schickt ein Weck-Signal (Wake-on-LAN). Ob dein PC wirklich startet, zeigt erst seine Antwort.</Text>
          {isPending(view.phase) && <Text variant="footnote">Die App schaut alle 5 Sekunden nach, solange dieser Bildschirm offen ist.</Text>}
        </View>
      </ScrollView>

      <Sheet
        visible={asked !== null}
        onClose={() => setAsked(null)}
        title={asked ? QUESTION[asked].title : ""}
        footer={
          <>
            <Button label={asked ? QUESTION[asked].confirm : ""} kind={asked === "wake" ? "primary" : "danger"} icon={asked === "restart" ? "refresh" : "power"} onPress={confirm} />
            <Button label="Abbrechen" kind="ghost" onPress={() => setAsked(null)} />
          </>
        }
      >
        {asked === "wake" ? (
          <Text variant="callout">Dein Handy schickt {pcName} ein Weck-Signal, im Heimnetz und, wenn eingerichtet, über den Weck-Helfer. Ob der PC startet, siehst du hier, sobald er antwortet.</Text>
        ) : (
          <>
            <Text variant="callout">Alle Programme werden geschlossen, auch mit ungespeicherter Arbeit. Am PC kann man es noch abbrechen.</Text>
            {fingerprint && (
              <View style={[styles.warn, { backgroundColor: colors.tints.violet.bg }]}>
                <Text variant="footnote">Danach fragt dein Handy nach deinem Fingerabdruck.</Text>
              </View>
            )}
          </>
        )}
      </Sheet>
    </Screen>
  );
}

const useStyles = themed(({ colors }) => ({
  fill: { flex: 1 },
  page: { paddingHorizontal: space.page, gap: space.md },
  status: { gap: space.md, padding: space.xl },
  statusTop: { flexDirection: "row", alignItems: "center", gap: space.md + 2 },
  facts: { flexDirection: "row", gap: space.sm },
  fact: { flex: 1, gap: 1, borderRadius: 16, paddingHorizontal: space.md, paddingVertical: 10, backgroundColor: colors.surfaceStrong },
  block: { gap: space.sm },
  hintRow: { flexDirection: "row", gap: space.sm },
  row: { flexDirection: "row", alignItems: "center", gap: space.md + 2 },
  actions: { gap: space.sm + 2 },
  notes: { gap: space.xs, paddingHorizontal: space.xs },
  warn: { borderRadius: radius.md, padding: space.md },
}));
