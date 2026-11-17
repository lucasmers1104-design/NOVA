import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as native from "@/lib/native";
import { renderWithQuery } from "@/test/render";
import { relayLine, RemoteSettings, type RemoteView } from "./RemoteSettings";

const VIEW: RemoteView = {
  enabled: false,
  requireFingerprint: true,
  graceSeconds: 30,
  companion: true,
  phones: 1,
  relayConfigured: true,
  relay: { state: "off", error: null, lastContact: null, phones: 0 },
  wakeHelper: false,
  mac: "AA:BB:CC:DD:EE:FF",
  macOverride: null,
  broadcast: ["192.168.178.255"],
  events: [],
};

describe("RemoteSettings", () => {
  let call: ReturnType<typeof vi.spyOn>;
  let view: RemoteView;

  beforeEach(() => {
    view = { ...VIEW };
    vi.spyOn(native, "isDesktop").mockReturnValue(true);
    call = vi.spyOn(native, "callNative").mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "remote_configure") view = { ...view, ...(args as Partial<RemoteView>) };
      if (command === "remote_wol_check") return { items: [{ level: "ok", text: "Schnellstart ist aus." }, { level: "bad", text: "„Bei Magic Packet aufwecken“ ist am Adapter ausgeschaltet." }], adapter: "Ethernet", mac: VIEW.mac, broadcast: VIEW.broadcast };
      return view;
    });
  });

  it("turns remote control on", async () => {
    const user = userEvent.setup();
    renderWithQuery(<RemoteSettings />);
    await user.click(await screen.findByRole("switch", { name: "Fernsteuerung" }));
    expect(call).toHaveBeenCalledWith("remote_configure", { enabled: true });
  });

  it("shows what the Wake-on-LAN check found", async () => {
    const user = userEvent.setup();
    renderWithQuery(<RemoteSettings />);
    await user.click(await screen.findByRole("button", { name: "Prüfen" }));
    expect(await screen.findByText("„Bei Magic Packet aufwecken“ ist am Adapter ausgeschaltet.")).toBeInTheDocument();
    expect(screen.getByText(/AA:BB:CC:DD:EE:FF/)).toBeInTheDocument();
  });

  it("can't be turned on without the Companion plugin", async () => {
    call.mockImplementation(async () => ({ ...VIEW, companion: false }));
    renderWithQuery(<RemoteSettings />);
    expect(await screen.findByRole("switch", { name: "Fernsteuerung" })).toBeDisabled();
    expect(screen.getByText(/Plugin „NOVA Companion“/)).toBeInTheDocument();
  });

  it("says honestly how far the PC can be reached", () => {
    expect(relayLine({ ...VIEW, enabled: false }).tone).toBe("off");
    expect(relayLine({ ...VIEW, enabled: true, relayConfigured: false }).text).toContain("Nur im Heimnetz");
    expect(relayLine({ ...VIEW, enabled: true, relay: { state: "connected", error: null, lastContact: 1, phones: 2 } }).text).toContain("2 Handys");
    expect(relayLine({ ...VIEW, enabled: true, relay: { state: "error", error: "Timeout", lastContact: null, phones: 0 } }).text).toContain("Timeout");
  });
});
