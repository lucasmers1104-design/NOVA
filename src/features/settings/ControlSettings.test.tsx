import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as native from "@/lib/native";
import { renderWithQuery } from "@/test/render";
import { bridgeLine, ControlSettings, type ControlView, type MinecraftProfile, minecraftLine, profileLine } from "./ControlSettings";

const PROFILE: MinecraftProfile = { name: "ModTest", launcher: "Modrinth", dir: "C:\\mc\\ModTest", modsDir: "C:\\mc\\ModTest\\mods", minecraft: "1.21.11", fabric: true, bridge: false, baritone: false, running: true, supported: true, automatic: false };

const VIEW: ControlView = {
  prefs: { games: false, gameMinutes: 10, allowedServers: [], autoSetup: true, customFolders: [] },
  minecraft: { installed: true, running: false, sensitivity: 0.5, fov: 70, notes: "" },
  inControl: false,
  profiles: [PROFILE, { ...PROFILE, name: "Server", dir: "C:\\mc\\Server", minecraft: "26.3", supported: false, running: false }],
  bridge: { connected: true, inWorld: true, server: "mc.friends.example", baritone: true, allowed: false, error: null },
  supportedVersions: "1.20.1 bis 1.21.11",
  supportedList: ["1.21.11", "1.21.10", "1.21.1", "1.20.1"],
};

describe("ControlSettings", () => {
  let call: ReturnType<typeof vi.spyOn>;
  let view: ControlView;

  beforeEach(() => {
    view = structuredClone(VIEW);
    vi.spyOn(native, "isDesktop").mockReturnValue(true);
    call = vi.spyOn(native, "callNative").mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "control_configure") view = { ...view, prefs: { ...view.prefs, ...(args as Partial<ControlView["prefs"]>) } };
      return view;
    });
  });

  it("allows game control only when switched on", async () => {
    const user = userEvent.setup();
    renderWithQuery(<ControlSettings />);
    const toggle = await screen.findByRole("switch", { name: "Spiele steuern" });
    expect(toggle).not.toBeChecked();
    await user.click(toggle);
    expect(call).toHaveBeenCalledWith("control_configure", { games: true });
  });

  it("offers to stop while NOVA has mouse and keyboard", async () => {
    const user = userEvent.setup();
    call.mockImplementation(async () => ({ ...VIEW, inControl: true }));
    renderWithQuery(<ControlSettings />);
    await user.click(await screen.findByRole("button", { name: "Jetzt stoppen" }));
    expect(call).toHaveBeenCalledWith("control_stop");
  });

  it("installs NOVA Bridge into a supported profile only", async () => {
    const user = userEvent.setup();
    call.mockImplementation(async (command: string) => (command === "minecraft_install" ? "NOVA Bridge für Minecraft 1.21.11 installiert." : VIEW));
    renderWithQuery(<ControlSettings />);
    const buttons = await screen.findAllByRole("button", { name: "Installieren" });
    expect(buttons).toHaveLength(1);
    await user.click(buttons[0]!);
    expect(call).toHaveBeenCalledWith("minecraft_install", { dir: PROFILE.dir });
  });

  it("switches automatic setup", async () => {
    const user = userEvent.setup();
    call.mockImplementation(async (command: string, args?: Record<string, unknown>) => (command === "control_configure" ? { ...VIEW, prefs: { ...VIEW.prefs, games: true, ...args } } : { ...VIEW, prefs: { ...VIEW.prefs, games: true } }));
    renderWithQuery(<ControlSettings />);
    await user.click(await screen.findByRole("switch", { name: "Automatisch einrichten" }));
    expect(call).toHaveBeenCalledWith("control_configure", { autoSetup: false });
  });

  it("allows the current server only when the user clicks it", async () => {
    const user = userEvent.setup();
    renderWithQuery(<ControlSettings />);
    await user.click(await screen.findByRole("button", { name: "mc.friends.example erlauben" }));
    expect(call).toHaveBeenCalledWith("control_allow_server", { server: "mc.friends.example", allowed: true });
  });

  it("says what each profile and the bridge need", () => {
    expect(profileLine(PROFILE)).toContain("läuft gerade");
    expect(profileLine({ ...PROFILE, minecraft: "26.3", supported: false })).toContain("noch nicht unterstützt");
    expect(profileLine({ ...PROFILE, fabric: false, supported: false })).toContain("ohne Fabric");
    expect(profileLine({ ...PROFILE, automatic: true }, "1.20.1 bis 1.21.11", true)).toContain("von selbst");
    expect(profileLine({ ...PROFILE, bridge: true, baritone: true }, "x", true)).toContain("sind drin");
    expect(bridgeLine(null)).toContain("läuft gerade nicht");
    expect(bridgeLine({ connected: false, inWorld: false, server: null, baritone: false, allowed: false, error: "x" })).toContain("antwortet nicht");
    expect(bridgeLine({ connected: true, inWorld: true, server: "singleplayer", baritone: true, allowed: true, error: null })).toContain("Bäume fällen");
    expect(bridgeLine(VIEW.bridge)).toContain("liest NOVA nur");
  });

  it("describes Minecraft as found", () => {
    expect(minecraftLine(VIEW.minecraft)).toContain("Empfindlichkeit 100 %");
    expect(minecraftLine(VIEW.minecraft)).toContain("Sichtfeld 70°");
    expect(minecraftLine({ ...VIEW.minecraft, installed: false })).toContain("Standardtasten");
    expect(minecraftLine({ ...VIEW.minecraft, notes: "Raw input is off" })).toContain("Raw input is off");
  });
});
