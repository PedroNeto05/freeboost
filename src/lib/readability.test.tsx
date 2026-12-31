import { readFileSync } from "node:fs";
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { StatusMessage } from "@/components/layout/status-message";

// The owner could not read a small, thin, green line on the dark background ("O OneDrive não está instalado").
const sources = import.meta.glob<string>(["/src/**/*.{ts,tsx}", "!/src/**/*.test.{ts,tsx}", "!/src/test/**"], {
  query: "?raw",
  import: "default",
  eager: true,
});

/** Every string literal (class lists live in them) of the app's sources. */
const literals = Object.entries(sources).flatMap(([file, code]) =>
  [...code.matchAll(/"[^"\n]*"|`[^`]*`/g)].map(([text]) => ({ file, text })),
);
const offending = (pattern: RegExp) => literals.filter(({ text }) => pattern.test(text));

describe("readable text", () => {
  it("has no size below 13px", () => {
    const [, rem] = /--text-xs:\s*([\d.]+)rem;/.exec(readFileSync("src/index.css", "utf8"))!;
    expect(Number(rem) * 16).toBeGreaterThanOrEqual(13);
    expect(offending(/(?<![\w-])text-\[(?:(?:\d|1[0-2])(?:\.\d+)?px|0\.(?:[0-7]\d*|80?)rem)\]/)).toEqual([]);
  });

  it("does not fade text", () => {
    expect(offending(/(?<![\w-])text-(?:muted-)?foreground\/\d/)).toEqual([]);
  });

  it("does not clamp a sentence to a number of lines", () => {
    expect(offending(/line-clamp-\d/).filter(({ file }) => !file.startsWith("/src/components/ui/"))).toEqual([]);
  });

  it("colours only icons and short medium-weight labels, never a plain message", () => {
    const coloured = offending(/(?<![\w:-])text-(?:success|warning|destructive)(?![\w-])/).filter(
      // The kit's own variants; the hardware icons get their size where they are drawn.
      ({ file }) => !file.startsWith("/src/components/ui/") && !file.endsWith("hardware-meta.ts"),
    );
    expect(coloured.length).toBeGreaterThan(5);
    expect(coloured.filter(({ text }) => !/size-|font-(?:medium|semibold)/.test(text))).toEqual([]);
  });

  it("writes a status message in 14px normal colour, with only the icon coloured", () => {
    render(<StatusMessage tone="success">done</StatusMessage>);
    const message = screen.getByText("done");
    expect(message).toHaveClass("text-sm", "text-foreground");
    expect(message).not.toHaveClass("text-success");
    expect(message.querySelector("svg")).toHaveClass("text-success");
  });
});
