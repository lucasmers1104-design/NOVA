// NOVA Companion's Android module (android/src/main/java/dev/nova/bridge). On iOS, in
// Expo Go or in an app built before 1.1.0 it is missing: every call then says so
// instead of failing, and the app hides what needs it.
import { type EventSubscription, requireOptionalNativeModule } from "expo";

export interface BridgeNotification {
  key: string;
  app: string;
  appName: string;
  title: string;
  text: string;
  icon: string | null;
  posted: number;
}

export interface BridgeCall {
  callId: string;
  state: "ringing" | "active" | "ended";
  name: string | null;
  number: string | null;
  photo: string | null;
  canAnswer: boolean;
  canDecline: boolean;
}

interface NovaBridgeNative {
  hasNotificationAccess(): boolean;
  openNotificationAccess(): void;
  configure(notifications: boolean, calls: boolean, onlyAppNames: boolean, skipSilent: boolean): void;
  mayAnswerCalls(): boolean;
  callAction(callId: string, action: "accept" | "decline"): Promise<boolean>;
  activeCalls(): { callId: string; ringing: boolean }[];
  canInstallUpdates(): boolean;
  openInstallPermission(): void;
  installApk(contentUri: string): void;
  /** SHA-256 of a file (file:// or content:// URI) as lowercase hex, read in pieces so a large APK never sits in memory. */
  fileSha256(uri: string): Promise<string>;
  /** Wake-on-LAN (1.3.0+): the magic packet to each address and 255.255.255.255, ports 9 and 7, three rounds. Resolves with the datagrams sent. */
  sendMagicPacket?(mac: string, addresses: string[]): Promise<number>;
  addListener(event: "onNotification", listener: (notification: BridgeNotification) => void): EventSubscription;
  addListener(event: "onCall", listener: (call: BridgeCall) => void): EventSubscription;
}

export const NovaBridge = requireOptionalNativeModule<NovaBridgeNative>("NovaBridge");

/** The module is in this build of the app. */
export const bridgeAvailable = NovaBridge !== null;

/**
 * Sends the Wake-on-LAN packet from this phone into its current network. Throws when this
 * build can't (Expo Go, iOS, an app older than 1.3.0) or when nothing could be sent.
 * Sent is not started: only the PC's answer says it is on.
 */
export async function sendMagicPacket(mac: string, addresses: string[]): Promise<number> {
  if (!NovaBridge || typeof NovaBridge.sendMagicPacket !== "function") throw new Error("Wake-on-LAN ist in dieser Version der App nicht verfügbar.");
  try {
    return await NovaBridge.sendMagicPacket(mac, addresses);
  } catch (error) {
    throw new Error(error instanceof Error && error.message ? error.message : "Das Weck-Signal ließ sich nicht senden.");
  }
}
