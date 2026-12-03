// @vitest-environment node
import { describe, expect, it } from "vitest";
import fixture from "../fixtures/crypto.json";
import { b64, keyPair, unb64, utf8 } from "./crypto";
import { modeProof, openBox, phoneAuthorization, powerProof, remoteKeys, sealBox } from "./remote";

const input = (name: keyof typeof fixture.inputs) => unb64(fixture.inputs[name]);

// The same fixture is checked by src-tauri/src/remote/crypto.rs.
describe("remote control crypto", () => {
  const pcPub = keyPair(input("pcStatic")).public;
  const keys = remoteKeys(input("deviceStatic"), pcPub, fixture.deviceId);

  it("derives the same keys as the PC", () => {
    expect(b64(keys.up)).toBe(fixture.expected.remoteUp);
    expect(b64(keys.down)).toBe(fixture.expected.remoteDown);
    expect(keys.token).toBe(fixture.expected.remoteToken);
  });

  it("seals boxes like the PC and opens the PC's", () => {
    const nonce = unb64(fixture.remoteNonce);
    expect(sealBox(keys.up, fixture.deviceId, "up", utf8(fixture.plaintext), nonce)).toBe(fixture.expected.remoteBoxUp);
    expect(new TextDecoder().decode(openBox(keys.down, fixture.deviceId, "down", fixture.expected.remoteBoxDown))).toBe(fixture.plaintext);
  });

  it("refuses boxes for another direction, device or key, and forgeries", () => {
    const box = sealBox(keys.up, fixture.deviceId, "up", utf8("hi"));
    expect(new TextDecoder().decode(openBox(keys.up, fixture.deviceId, "up", box))).toBe("hi");
    expect(() => openBox(keys.up, fixture.deviceId, "down", box)).toThrow();
    expect(() => openBox(keys.up, "dev-2", "up", box)).toThrow();
    expect(() => openBox(keys.down, fixture.deviceId, "up", box)).toThrow();
    const bytes = unb64(box);
    bytes[bytes.length - 1]! ^= 1;
    expect(() => openBox(keys.up, fixture.deviceId, "up", b64(bytes))).toThrow();
    expect(() => openBox(keys.up, fixture.deviceId, "up", "AAAA")).toThrow();
  });

  it("uses a new nonce for every box", () => {
    expect(sealBox(keys.up, fixture.deviceId, "up", utf8("x"))).not.toBe(sealBox(keys.up, fixture.deviceId, "up", utf8("x")));
  });

  it("binds the power proof to the command", () => {
    const { id, action, ts } = fixture.command;
    expect(powerProof(input("approvalKey"), id, action as "shutdown", ts)).toBe(fixture.expected.powerProof);
    expect(powerProof(input("approvalKey"), id, "restart", ts)).not.toBe(fixture.expected.powerProof);
  });

  it("proves a mode change like the PC checks it", () => {
    const { id, mode, ts } = fixture.modeChange;
    expect(modeProof(input("approvalKey"), id, mode as "auto", ts)).toBe(fixture.expected.modeProof);
    expect(modeProof(input("approvalKey"), id, "manual", ts)).not.toBe(fixture.expected.modeProof);
    expect(modeProof(input("approvalKey"), id, "auto", ts + 1)).not.toBe(fixture.expected.modeProof);
  });

  it("builds the relay header", () => {
    expect(phoneAuthorization("0123abcd", "dev-1", "tok")).toBe("NovaPhone 0123abcd:dev-1:tok");
  });
});
