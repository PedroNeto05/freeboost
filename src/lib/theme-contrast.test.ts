import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync("src/index.css", "utf8");
const palettes = {
  dark: readPalette(":root"),
  light: readPalette(':root[data-theme="light"]'),
  "dark green": readPalette(':root[data-theme="dark-green"]'),
};

function readPalette(selector: string) {
  const start = css.indexOf(`\n${selector} {`);
  if (start === -1) throw new Error(`Missing palette ${selector}`);
  const block = css.slice(start, css.indexOf("}", start));
  return Object.fromEntries(
    Array.from(block.matchAll(/--([\w-]+):\s*([^;]+);/g), ([, token, value]) => [token, value]),
  );
}

function srgb(value: string) {
  if (/^#[0-9a-f]{6}$/i.test(value)) {
    return [1, 3, 5].map((start) => Number.parseInt(value.slice(start, start + 2), 16) / 255);
  }
  const match = /^oklch\(([\d.]+) ([\d.]+) ([\d.]+)\)$/.exec(value);
  if (!match) throw new Error(`Expected an opaque hex or OKLCH color, got ${value}`);
  const [lightness, chroma, hue] = match.slice(1).map(Number);
  const radians = (hue * Math.PI) / 180;
  const a = chroma * Math.cos(radians);
  const b = chroma * Math.sin(radians);

  // CSS Color 4 conversion from OKLab via LMS to linear sRGB.
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const linear = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return linear.map((component) => {
    const channel = Math.max(0, Math.min(1, component));
    return channel <= 0.0031308 ? 12.92 * channel : 1.055 * channel ** (1 / 2.4) - 0.055;
  });
}

function luminance(rgb: number[]) {
  const [r, g, b] = rgb.map((value) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: number[], b: number[]) {
  const [first, second] = [luminance(a), luminance(b)];
  return (Math.max(first, second) + 0.05) / (Math.min(first, second) + 0.05);
}

function tint(color: number[], background: number[], alpha: number) {
  return background.map((channel, index) => color[index] * alpha + channel * (1 - alpha));
}

const surfaces = ["background", "card", "popover", "sidebar", "muted"];
const textColors = ["foreground", "muted-foreground", "primary", "warning", "success", "destructive"];

it("defines the same theme variables in all three palettes", () => {
  const darkTokens = Object.keys(palettes.dark).sort();
  expect(Object.keys(palettes.light).sort()).toEqual(darkTokens);
  expect(Object.keys(palettes["dark green"]).sort()).toEqual(darkTokens);
});

describe.each(Object.entries(palettes))("%s palette", (_theme, palette) => {
  const color = (name: string) => srgb(palette[name]);

  function belowMinimum(pairs: [foreground: string, background: string][], minimum: number) {
    return pairs
      .map(([foreground, background]) => ({
        pair: `${foreground} on ${background}`,
        ratio: contrast(color(foreground), color(background)),
      }))
      .filter(({ ratio }) => ratio < minimum);
  }

  it("has WCAG AA text contrast on the main surfaces", () => {
    const pairs: [string, string][] = [];
    for (const surface of surfaces) {
      for (const text of textColors) pairs.push([text, surface]);
    }

    for (const surface of [
      "card",
      "popover",
      "sidebar",
      "secondary",
      "accent",
      "sidebar-accent",
      "primary",
      "sidebar-primary",
      "warning",
      "destructive",
      "recommended",
    ]) {
      pairs.push([`${surface}-foreground`, surface]);
    }
    pairs.push(
      ["primary-foreground", "primary-hover"],
      ["sidebar-primary", "sidebar-accent"],
      ["muted-foreground", "sidebar-accent"],
    );
    expect(belowMinimum(pairs, 4.5)).toEqual([]);
  });

  it("keeps text legible in tinted cards and destructive actions", () => {
    for (const surface of ["background", "card", "popover", "muted"]) {
      const background = color(surface);
      const destructive = color("destructive");
      expect(
        contrast(destructive, tint(destructive, background, 0.08)),
        `destructive on tinted ${surface}`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrast(color("muted-foreground"), tint(color("primary"), background, 0.12)),
        `muted text on selected ${surface}`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("has 3:1 contrast for focus rings, control borders, icons and meter fills", () => {
    const pairs: [string, string][] = [["sidebar-ring", "sidebar-accent"]];
    for (const surface of [...surfaces, "accent", "sidebar-accent"]) {
      for (const token of ["ring", "control-border", "primary", "warning", "success", "destructive"]) {
        pairs.push([token, surface]);
      }
    }
    expect(belowMinimum(pairs, 3)).toEqual([]);
  });

  it("matches the native background to the CSS background to the nearest sRGB channel", () => {
    expect(color("window-background").map((channel) => Math.round(channel * 255))).toEqual(
      color("background").map((channel) => Math.round(channel * 255)),
    );
  });
});
