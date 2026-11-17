import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as native from "@/lib/native";
import { renderWithQuery } from "@/test/render";
import { ControlSettings, type ControlView, minecraftLine } from "./ControlSettings";

const VIEW: ControlView = {
  prefs: { games: false, gameMinutes: 10 },
  minecraft: { installed: true, running: false, sensitivity: 0.5, fov: 70, notes: "" },
  inControl: false,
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

  it("describes Minecraft as found", () => {
    expect(minecraftLine(VIEW.minecraft)).toContain("Empfindlichkeit 100 %");
    expect(minecraftLine(VIEW.minecraft)).toContain("Sichtfeld 70°");
    expect(minecraftLine({ ...VIEW.minecraft, installed: false })).toContain("Standardtasten");
    expect(minecraftLine({ ...VIEW.minecraft, notes: "Raw input is off" })).toContain("Raw input is off");
  });
});
