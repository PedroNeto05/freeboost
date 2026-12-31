import { describe, expect, it } from "vitest";
import { localizedNotes } from "./release-notes";

const BILINGUAL = `
<!-- lang:en -->
First public release.

- Faster cleanup.
<!-- lang:pt-BR -->
Primeira versão pública.

- Limpeza mais rápida.
`;

describe("localizedNotes", () => {
  it("returns only the half of the requested language", () => {
    expect(localizedNotes(BILINGUAL, "en")).toBe("First public release.\n\n- Faster cleanup.");
    expect(localizedNotes(BILINGUAL, "pt-BR")).toBe("Primeira versão pública.\n\n- Limpeza mais rápida.");
  });

  it("falls back to English when the requested half is missing or empty", () => {
    expect(localizedNotes("<!-- lang:en -->\nEnglish only", "pt-BR")).toBe("English only");
    expect(localizedNotes("<!-- lang:en -->\nEnglish\n<!-- lang:pt-BR -->\n", "pt-BR")).toBe("English");
  });

  it("returns the whole text when there are no markers (old releases)", () => {
    expect(localizedNotes("  Bug fixes.  ", "pt-BR")).toBe("Bug fixes.");
  });

  it("accepts loose spacing in the marker but only on a line of its own", () => {
    expect(localizedNotes("  <!--lang: pt-BR-->  \nOi\n<!-- lang:en -->\nHi", "pt-BR")).toBe("Oi");
    // A marker in the middle of a line is text, not a language switch.
    expect(localizedNotes("See <!-- lang:pt-BR --> here", "pt-BR")).toBe("See <!-- lang:pt-BR --> here");
  });

  it("returns undefined for empty notes", () => {
    expect(localizedNotes(null, "en")).toBeUndefined();
    expect(localizedNotes(undefined, "en")).toBeUndefined();
    expect(localizedNotes("   \n ", "en")).toBeUndefined();
  });
});
