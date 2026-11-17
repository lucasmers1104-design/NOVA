import { afterEach, describe, expect, it } from "vitest";
import { keepAsWritten, normalizeGerman } from "./normalize.de";
import { respell } from "./pronunciation";

const ENTRIES = [
  { word: "Willow Ziraptor", respelling: "Willo Sieraptor" },
  { word: "Willow", respelling: "Wiloh" },
  { word: "Jürgen", respelling: "Jürjen" },
  { word: "Aether", respelling: null },
  { word: "C#", respelling: "C Sharp" },
];

describe("respelling for Windows voices", () => {
  it("replaces whole words in any case, the longest entry first", () => {
    expect(respell("Hallo willow ziraptor und Willow!", ENTRIES)).toBe("Hallo Willo Sieraptor und Wiloh!");
    expect(respell("Willowbaum bleibt.", ENTRIES)).toBe("Willowbaum bleibt.");
    expect(respell("Willow\n Ziraptor", ENTRIES)).toBe("Willo Sieraptor");
  });

  it("treats umlauts as letters", () => {
    expect(respell("Grüße an JÜRGEN, nicht an Jürgens Bruder.", ENTRIES)).toBe("Grüße an Jürjen, nicht an Jürgens Bruder.");
  });

  it("leaves words without a respelling alone, and words ending in a sign work", () => {
    expect(respell("Aether und C# heute", ENTRIES)).toBe("Aether und C Sharp heute");
    expect(respell("nichts davon", [])).toBe("nichts davon");
  });
});

describe("German text preparation", () => {
  afterEach(() => keepAsWritten([]));

  it("leaves the user's own words as written", () => {
    expect(normalizeGerman("Ich öffne YouTube und die KI.")).toBe("Ich öffne Jutjub und die K I.");
    keepAsWritten(["YouTube", "ki"]);
    expect(normalizeGerman("Ich öffne YouTube und die KI.")).toBe("Ich öffne YouTube und die KI.");
  });
});
