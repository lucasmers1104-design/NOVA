// Remote PC control (1.12.2): the phone reaches its PC from outside the home network through
// the user's NOVA-Relay. The relay only carries sealed boxes; it can neither read nor forge
// a command. The same construction is in src-tauri/src/remote/crypto.rs, both checked
// against fixtures/crypto.json.
//
// SECURITY: keys come from the static X25519 keys of the pairing (dh(device, pc)), so no
// new secret is ever sent anywhere. Three keys per phone: `up` seals phone → PC, `down`
// PC → phone, and `token` is what the phone shows the relay (the relay stores only its
// SHA-256 and learns nothing about `up` or `down` from it). Each box has a random 12-byte
// nonce and its direction and device in the AAD, so a box can't be turned around or
// handed to another phone. Replays are refused by the PC (message id + timestamp).

import { gcm } from "@noble/ciphers/aes.js";
import { hkdf } from "@noble/hashes/hkdf.js";
import { hmac } from "@noble/hashes/hmac.js";
import { sha256 } from "@noble/hashes/sha2.js";
import { b64, concat, dh, randomBytes, unb64, utf8 } from "./crypto";
import type { ApprovalMode, PowerAction } from "./messages";

export interface RemoteKeys {
  /** Phone → PC. */
  up: Uint8Array;
  /** PC → phone. */
  down: Uint8Array;
  /** What the phone shows the relay, base64url. */
  token: string;
}

/** The phone's remote keys for its PC. The PC derives the same from its side of the DH. */
export function remoteKeys(deviceSecret: Uint8Array, pcPub: Uint8Array, deviceId: string): RemoteKeys {
  const okm = hkdf(sha256, dh(deviceSecret, pcPub), utf8("nova-companion v1 remote"), utf8(`nova-companion v1 remote ${deviceId}`), 96);
  return { up: okm.slice(0, 32), down: okm.slice(32, 64), token: b64(okm.slice(64, 96)) };
}

export type Direction = "up" | "down";

const aad = (deviceId: string, direction: Direction) => utf8(`nova-remote v1|${deviceId}|${direction}`);

/** Largest box the relay carries (base64url characters). */
export const MAX_BOX_CHARS = 8192;

/** base64url(nonce ‖ AES-256-GCM(plaintext)). */
export function sealBox(key: Uint8Array, deviceId: string, direction: Direction, plaintext: Uint8Array, nonce: Uint8Array = randomBytes(12)): string {
  return b64(concat(nonce, gcm(key, nonce, aad(deviceId, direction)).encrypt(plaintext)));
}

/** SECURITY: throws for anything that wasn't sealed with this key, for this device and direction. */
export function openBox(key: Uint8Array, deviceId: string, direction: Direction, box: string): Uint8Array {
  if (box.length > MAX_BOX_CHARS) throw new Error("box too large");
  const bytes = unb64(box);
  if (bytes.length < 12 + 16) throw new Error("box too short");
  return gcm(key, bytes.subarray(0, 12), aad(deviceId, direction)).decrypt(bytes.subarray(12));
}

/** SECURITY: the fingerprint-bound approval key confirms exactly this command. */
export function powerProof(approvalKey: Uint8Array, id: string, action: PowerAction, ts: number): string {
  return b64(hmac(sha256, approvalKey, utf8(`${id}|power|${action}|${ts}`)));
}

/** SECURITY: the fingerprint-bound approval key confirms exactly this mode change (`mode.set`). */
export function modeProof(approvalKey: Uint8Array, id: string, mode: ApprovalMode, ts: number): string {
  return b64(hmac(sha256, approvalKey, utf8(`${id}|mode|${mode}|${ts}`)));
}

/** The relay's Authorization header for a phone: "NovaPhone <mailbox>:<deviceId>:<token>". */
export function phoneAuthorization(mailbox: string, deviceId: string, token: string): string {
  return `NovaPhone ${mailbox}:${deviceId}:${token}`;
}
