import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as native from "@/lib/native";
import { renderWithQuery } from "@/test/render";
import { type ClosingView, ClosingCard, roundState } from "./ClosingCard";

const VIEW: ClosingView = {
  config: { enabled: true, silenceSeconds: 30, maxSeconds: 120, notice: true },
  sttReady: true,
  relayConfigured: true,
  rounds: [
    {
      id: "0123456789abcdef",
      server: "Zocken Gang",
      channel: "Lobby",
      startedAt: 1_762_600_000_000,
      endedAt: 1_762_600_060_000,
      state: "done",
      detail: null,
      informed: 2,
      messages: [
        { userId: "111", speaker: "Max", saidAt: 1_762_600_010_000, seconds: 3.2, text: "Sag Luca, ich bring Chips mit.", endsRound: false },
        { userId: "222", speaker: "Tim", saidAt: 1_762_600_020_000, seconds: 1.1, text: "Das war's.", endsRound: true },
      ],
    },
  ],
};

describe("ClosingCard", () => {
  let call: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    vi.spyOn(native, "isDesktop").mockReturnValue(true);
    call = vi.spyOn(native, "callNative").mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "closing_configure") return { ...VIEW, config: { ...VIEW.config, ...args } };
      return VIEW;
    });
  });

  it("shows server, channel, speakers, what they said and how the round ended", async () => {
    renderWithQuery(<ClosingCard />);
    expect(await screen.findByText("„Sag Luca, ich bring Chips mit.“")).toBeInTheDocument();
    expect(screen.getByText("Max")).toBeInTheDocument();
    expect(screen.getByText("Tim")).toBeInTheDocument();
    expect(screen.getByText(/Lobby/)).toBeInTheDocument();
    expect(screen.getByText(/Zocken Gang/)).toBeInTheDocument();
    expect(screen.getByText("Beendet mit „Das war's“")).toBeInTheDocument();
  });

  it("turns the round off", async () => {
    const user = userEvent.setup();
    renderWithQuery(<ClosingCard />);
    await user.click(await screen.findByRole("button", { name: "Einstellungen" }));
    await user.click(screen.getByRole("switch", { name: "Nach Nachrichten fragen" }));
    expect(call).toHaveBeenCalledWith("closing_configure", { enabled: false });
  });

  it("says when the offline recognizer is missing", async () => {
    call.mockImplementation(async () => ({ ...VIEW, sttReady: false, rounds: [] }));
    renderWithQuery(<ClosingCard />);
    expect(await screen.findByText(/braucht NOVA die Offline-Spracherkennung/)).toBeInTheDocument();
  });

  it("names every state honestly", () => {
    expect(roundState({ state: "listening", detail: null }).tone).toBe("live");
    expect(roundState({ state: "silent", detail: null }).text).toContain("niemand");
    expect(roundState({ state: "error", detail: "Relay weg" }).text).toBe("Abgebrochen: Relay weg");
  });
});
