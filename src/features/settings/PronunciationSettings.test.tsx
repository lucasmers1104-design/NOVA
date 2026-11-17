import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { PronunciationEntry } from "@/features/nova-assistant/speech/pronunciation";
import * as native from "@/lib/native";
import { renderWithQuery } from "@/test/render";
import { type Heard, PronunciationSettings } from "./PronunciationSettings";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}), emitTo: vi.fn(async () => {}) }));

const WILLOW: PronunciationEntry = {
  id: "say-1",
  word: "Willow Ziraptor",
  language: "de",
  ipa: "vˈɪloː tsiːʁˈaptoːɐ",
  respelling: "Willo Sieraptor",
  context: "Name meines Drachen",
  source: "voice",
  heard: "Willow Ziraptor",
  createdAt: 1,
  updatedAt: 1,
};

const HEARD: Heard = { heard: "Nyx", candidates: [{ language: "de", ipa: "nˈʏks" }, { language: "en", ipa: "nˈɪks" }], note: null };

describe("PronunciationSettings", () => {
  let call: ReturnType<typeof vi.spyOn>;
  let entries: PronunciationEntry[];

  beforeEach(() => {
    entries = [WILLOW];
    vi.spyOn(native, "isDesktop").mockReturnValue(true);
    // Previews play through an <audio>; jsdom has none.
    URL.createObjectURL = vi.fn(() => "blob:wav");
    URL.revokeObjectURL = vi.fn();
    vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(async function (this: HTMLMediaElement) {
      this.onended?.(new Event("ended"));
    });
    call = vi.spyOn(native, "callNative").mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case "pronunciation_list":
          return entries;
        case "pronunciation_listen":
          return HEARD;
        case "pronunciation_preview":
          return new ArrayBuffer(8);
        case "pronunciation_save": {
          const draft = (args as { entry: PronunciationEntry }).entry;
          return { entry: { ...WILLOW, ...draft, id: draft.id ?? "say-2", ipa: draft.ipa ?? "x" }, unknown: [], note: null };
        }
        case "pronunciation_delete":
          entries = [];
          return null;
        default:
          throw new Error(`unexpected ${command}`);
      }
    });
  });

  it("lists each word with how it sounds, its IPA, context and where it came from", async () => {
    renderWithQuery(<PronunciationSettings />);
    const list = await screen.findByRole("list");
    expect(within(list).getByText("Willow Ziraptor")).toBeInTheDocument();
    expect(within(list).getByText(/klingt wie „Willo Sieraptor“/)).toBeInTheDocument();
    expect(within(list).getByText("/vˈɪloː tsiːʁˈaptoːɐ/")).toBeInTheDocument();
    expect(within(list).getByText("Name meines Drachen")).toBeInTheDocument();
    expect(within(list).getByText("vorgesprochen")).toBeInTheDocument();
  });

  it("adds a typed word; the IPA is made from how it sounds", async () => {
    const user = userEvent.setup();
    renderWithQuery(<PronunciationSettings />);
    const form = await screen.findByRole("form", { name: "Neues Wort" });
    await user.type(within(form).getByPlaceholderText("z. B. Willow Ziraptor"), "Aether");
    await user.type(within(form).getByPlaceholderText("z. B. Willo Sie-rap-tor"), "Ieser");
    await user.click(within(form).getByRole("radio", { name: "Englisch" }));
    await user.click(within(form).getByRole("button", { name: "Hinzufügen" }));
    expect(call).toHaveBeenCalledWith("pronunciation_save", {
      entry: { id: null, word: "Aether", language: "en", respelling: "Ieser", ipa: null, context: null, source: "typed", heard: null },
    });
  });

  it("learns from the user's voice, says honestly how, and saves what was picked", async () => {
    const user = userEvent.setup();
    renderWithQuery(<PronunciationSettings />);
    const form = await screen.findByRole("form", { name: "Neues Wort" });
    await user.click(within(form).getByRole("button", { name: "Vorsprechen" }));
    const suggestions = await within(form).findByLabelText("Vorschläge");
    expect(within(suggestions).getByText(/nicht aus einer Lautanalyse deiner Stimme/)).toBeInTheDocument();
    expect(within(suggestions).getByText("nˈɪks")).toBeInTheDocument();
    // Each suggestion can be heard first.
    await user.click(within(suggestions).getByRole("button", { name: "Englisch anhören" }));
    expect(call).toHaveBeenCalledWith("pronunciation_preview", { word: "Nyx", language: "en", respelling: null, ipa: "nˈɪks" });
    await user.click(within(suggestions).getAllByRole("button", { name: "Übernehmen" })[1]!);
    expect(within(form).getByPlaceholderText("z. B. Willow Ziraptor")).toHaveValue("Nyx");
    await user.click(within(form).getByRole("button", { name: "Hinzufügen" }));
    expect(call).toHaveBeenCalledWith("pronunciation_save", {
      entry: { id: null, word: "Nyx", language: "en", respelling: "Nyx", ipa: "nˈɪks", context: null, source: "voice", heard: "Nyx" },
    });
  });

  it("a new respelling makes the IPA again when an entry is edited", async () => {
    const user = userEvent.setup();
    renderWithQuery(<PronunciationSettings />);
    await user.click(await screen.findByRole("button", { name: "Willow Ziraptor bearbeiten" }));
    const form = screen.getByRole("form", { name: "Willow Ziraptor bearbeiten" });
    const context = within(form).getByLabelText("Zusammenhang");
    await user.clear(context);
    await user.type(context, "Drache");
    const sound = within(form).getByPlaceholderText("z. B. Willo Sie-rap-tor");
    await user.clear(sound);
    await user.type(sound, "Willo Zi-Raptor");
    await user.click(within(form).getByRole("button", { name: "Speichern" }));
    expect(call).toHaveBeenCalledWith("pronunciation_save", {
      entry: { id: "say-1", word: "Willow Ziraptor", language: "de", respelling: "Willo Zi-Raptor", ipa: null, context: "Drache", source: "voice", heard: "Willow Ziraptor" },
    });
  });

  it("keeps a hand-made IPA when only the context changes", async () => {
    const user = userEvent.setup();
    renderWithQuery(<PronunciationSettings />);
    await user.click(await screen.findByRole("button", { name: "Willow Ziraptor bearbeiten" }));
    const form = screen.getByRole("form", { name: "Willow Ziraptor bearbeiten" });
    await user.clear(within(form).getByLabelText("Zusammenhang"));
    await user.click(within(form).getByRole("button", { name: "Speichern" }));
    expect(call).toHaveBeenCalledWith("pronunciation_save", { entry: expect.objectContaining({ id: "say-1", ipa: WILLOW.ipa, context: null }) });
  });

  it("plays an entry with the user's voice", async () => {
    const user = userEvent.setup();
    renderWithQuery(<PronunciationSettings />);
    await user.click(await screen.findByRole("button", { name: "Willow Ziraptor anhören" }));
    expect(call).toHaveBeenCalledWith("pronunciation_preview", { word: "Willow Ziraptor", language: "de", respelling: "Willo Sieraptor", ipa: WILLOW.ipa });
  });

  it("asks before deleting", async () => {
    const user = userEvent.setup();
    renderWithQuery(<PronunciationSettings />);
    await user.click(await screen.findByRole("button", { name: "Willow Ziraptor löschen" }));
    expect(call).not.toHaveBeenCalledWith("pronunciation_delete", expect.anything());
    await user.click(screen.getByRole("button", { name: "Löschen" }));
    expect(call).toHaveBeenCalledWith("pronunciation_delete", { id: "say-1" });
    await waitFor(() => expect(screen.getByText(/Noch keine Wörter/)).toBeInTheDocument());
  });

  it("shows why learning from the voice didn't work", async () => {
    const user = userEvent.setup();
    call.mockImplementation(async (command: string) => {
      if (command === "pronunciation_list") return [];
      throw new Error("Zum Vorsprechen braucht NOVA die Offline-Spracherkennung.");
    });
    const { useNotifications } = await import("@/features/notifications/store");
    renderWithQuery(<PronunciationSettings />);
    await user.click(await screen.findByRole("button", { name: "Vorsprechen" }));
    await waitFor(() => expect(JSON.stringify(useNotifications.getState())).toContain("Offline-Spracherkennung"));
  });
});
