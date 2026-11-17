import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as native from "@/lib/native";
import { renderWithQuery } from "@/test/render";
import { filterMemories, type Memory, MemoryManager } from "./MemoryManager";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const DAY = 86_400_000;
const memory = (id: string, text: string, rest: Partial<Memory> = {}): Memory => ({
  id,
  text,
  kind: "fact",
  projectId: null,
  projectName: null,
  pinned: false,
  source: "chat",
  createdAt: 1_763_337_600_000,
  updatedAt: 1_763_337_600_000,
  usedAt: null,
  uses: 0,
  ...rest,
});

const PROJECTS = [
  { id: "p-nova", name: "NOVA", color: "", archived: false, createdAt: 0, updatedAt: 0 },
  { id: "p-mc", name: "Minecraft", color: "", archived: false, createdAt: 0, updatedAt: 0 },
];
const PREFS = { provider: null, models: {}, effort: "medium", monthlyLimitUsd: null, speakReplies: false, voice: "", speechRate: 1, speechVolume: 1, language: "de-DE", keepListening: true, autoMode: false, memory: true };

describe("MemoryManager", () => {
  let memories: Memory[];
  let call: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    memories = [
      memory("m1", "Nova soll Minecraft steuern können", { kind: "feature", projectId: "p-nova", projectName: "NOVA", pinned: true }),
      memory("m2", "Im Minecraft-Projekt bauen wir eine Burg", { kind: "project", projectId: "p-mc", projectName: "Minecraft", updatedAt: 1_763_337_600_000 - DAY }),
      memory("m3", "Mein Hauptspiel ist Fortnite", { kind: "preference", source: "manual" }),
    ];
    vi.spyOn(native, "isDesktop").mockReturnValue(true);
    call = vi.spyOn(native, "callNative").mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case "memory_list":
          return memories;
        case "productivity_load":
          return { projects: PROJECTS, tasks: [], notes: [] };
        case "assistant_agent_status":
        case "assistant_agent_configure":
          return { prefs: { ...PREFS, ...((args?.prefs as object) ?? {}) } };
        case "memory_search":
          return memories.filter((m) => m.text.toLowerCase().includes(String(args?.query).toLowerCase()));
        case "memory_update": {
          const { id, ...fields } = args as { id: string } & Partial<Memory>;
          memories = memories.map((m) => (m.id === id ? { ...m, ...fields } : m));
          return memories.find((m) => m.id === id);
        }
        case "memory_delete":
          memories = memories.filter((m) => m.id !== args?.id);
          return undefined;
        case "memory_add": {
          const added = memory("m4", String(args?.text), { kind: args?.kind as Memory["kind"], projectId: (args?.projectId as string) ?? null, source: "manual" });
          memories = [added, ...memories];
          return added;
        }
      }
      throw new Error(`unexpected ${command}`);
    });
  });

  it("lists every memory with its kind, project and count", async () => {
    renderWithQuery(<MemoryManager />);
    expect(await screen.findByText("Nova soll Minecraft steuern können")).toBeInTheDocument();
    const row = screen.getByText("Nova soll Minecraft steuern können").closest("li")!;
    expect(within(row).getByText("Funktionswunsch")).toBeInTheDocument();
    expect(within(row).getByText("NOVA")).toBeInTheDocument();
    expect(within(row).getByText(/immer im Blick/)).toBeInTheDocument();
    expect(screen.getByText("3 von 2000")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Nicht mehr anheften" })).toBeInTheDocument();
  });

  it("filters by project and kind", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    await screen.findByText("Nova soll Minecraft steuern können");
    await user.selectOptions(screen.getByRole("combobox", { name: "Nach Projekt filtern" }), "p-mc");
    expect(screen.getByText("Im Minecraft-Projekt bauen wir eine Burg")).toBeInTheDocument();
    expect(screen.queryByText("Nova soll Minecraft steuern können")).not.toBeInTheDocument();
    await user.selectOptions(screen.getByRole("combobox", { name: "Nach Projekt filtern" }), "none");
    expect(screen.getByText("Mein Hauptspiel ist Fortnite")).toBeInTheDocument();
    expect(screen.queryByText("Im Minecraft-Projekt bauen wir eine Burg")).not.toBeInTheDocument();
    await user.selectOptions(screen.getByRole("combobox", { name: "Nach Projekt filtern" }), "");
    await user.selectOptions(screen.getByRole("combobox", { name: "Nach Art filtern" }), "idea");
    expect(screen.getByText("Dazu ist nichts gespeichert.")).toBeInTheDocument();
  });

  it("searches through the backend", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    await screen.findByText("Nova soll Minecraft steuern können");
    await user.type(screen.getByRole("textbox", { name: "Im Gedächtnis suchen" }), "burg");
    await waitFor(() => expect(screen.queryByText("Nova soll Minecraft steuern können")).not.toBeInTheDocument());
    expect(screen.getByText("Im Minecraft-Projekt bauen wir eine Burg")).toBeInTheDocument();
    expect(call).toHaveBeenCalledWith("memory_search", { query: "burg", projectId: null, kind: null });
  });

  it("corrects a memory in place", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    const row = (await screen.findByText("Mein Hauptspiel ist Fortnite")).closest("li")!;
    await user.click(within(row).getByRole("button", { name: "Bearbeiten" }));
    const field = screen.getByRole("textbox", { name: "Erinnerung bearbeiten" });
    await user.clear(field);
    await user.type(field, "Mein Hauptspiel ist Valorant");
    await user.selectOptions(screen.getByRole("combobox", { name: "Projekt" }), "p-nova");
    await user.click(screen.getByRole("button", { name: "Speichern" }));
    expect(call).toHaveBeenCalledWith("memory_update", { id: "m3", text: "Mein Hauptspiel ist Valorant", kind: "preference", projectId: "p-nova" });
    expect(await screen.findByText("Mein Hauptspiel ist Valorant")).toBeInTheDocument();
  });

  it("cancels an edit without saving", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    const row = (await screen.findByText("Mein Hauptspiel ist Fortnite")).closest("li")!;
    await user.click(within(row).getByRole("button", { name: "Bearbeiten" }));
    await user.type(screen.getByRole("textbox", { name: "Erinnerung bearbeiten" }), " und Minecraft");
    await user.click(screen.getByRole("button", { name: "Abbrechen" }));
    expect(screen.getByText("Mein Hauptspiel ist Fortnite")).toBeInTheDocument();
    expect(call).not.toHaveBeenCalledWith("memory_update", expect.anything());
  });

  it("pins and unpins", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    const row = (await screen.findByText("Mein Hauptspiel ist Fortnite")).closest("li")!;
    await user.click(within(row).getByRole("button", { name: "Anheften" }));
    expect(call).toHaveBeenCalledWith("memory_update", { id: "m3", pinned: true });
  });

  it("deletes only after asking", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    const row = (await screen.findByText("Mein Hauptspiel ist Fortnite")).closest("li")!;
    await user.click(within(row).getByRole("button", { name: "Löschen" }));
    expect(await screen.findByText(/NOVA vergisst „Mein Hauptspiel ist Fortnite“/)).toBeInTheDocument();
    expect(call).not.toHaveBeenCalledWith("memory_delete", expect.anything());
    const dialog = screen.getByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Löschen" }));
    expect(call).toHaveBeenCalledWith("memory_delete", { id: "m3" });
    await waitFor(() => expect(screen.queryByText("Mein Hauptspiel ist Fortnite")).not.toBeInTheDocument());
  });

  it("adds a memory with its kind and project", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    await screen.findByText("Nova soll Minecraft steuern können");
    await user.type(screen.getByRole("textbox", { name: "Etwas, das NOVA sich merken soll" }), "Die Burg bekommt einen Hafen");
    await user.selectOptions(screen.getByRole("combobox", { name: "Art der neuen Erinnerung" }), "idea");
    await user.selectOptions(screen.getByRole("combobox", { name: "Projekt der neuen Erinnerung" }), "p-mc");
    await user.click(screen.getByRole("button", { name: "Merken" }));
    expect(call).toHaveBeenCalledWith("memory_add", { text: "Die Burg bekommt einen Hafen", kind: "idea", projectId: "p-mc", pinned: false });
    expect(await screen.findByText("Die Burg bekommt einen Hafen")).toBeInTheDocument();
  });

  it("turns the memory off", async () => {
    const user = userEvent.setup();
    renderWithQuery(<MemoryManager />);
    const toggle = await screen.findByRole("switch", { name: "NOVA merkt sich Dinge" });
    await waitFor(() => expect(toggle).toBeEnabled());
    await user.click(toggle);
    expect(call).toHaveBeenCalledWith("assistant_agent_configure", { prefs: { ...PREFS, memory: false } });
    expect(await screen.findByText(/Aus\. NOVA merkt sich nichts Neues/)).toBeInTheDocument();
  });

  it("keeps project filters exact", () => {
    expect(filterMemories(memories, "p-nova", "").map((m) => m.id)).toEqual(["m1"]);
    expect(filterMemories(memories, "none", "preference").map((m) => m.id)).toEqual(["m3"]);
    expect(filterMemories(memories, "", "").length).toBe(3);
  });
});
