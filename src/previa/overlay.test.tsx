import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { setTestLanguage, TEST_LANGUAGES } from "@/test/render";
import { type Config, DEFAULTS } from "./config";
import data from "./hud/sprites.json";
import { crosshairShapes, Hud, magnifierZoom, radarGeometry } from "./overlay";

const config = (changes: Partial<Config> = {}): Config => ({ ...DEFAULTS, ...changes });

describe("crosshair geometry", () => {
  // Checked pixel by pixel against the game: static cross, length 2, thickness 2, gap 1, no outline.
  const PROVEN = config({
    cl_crosshairstyle: 4,
    cl_crosshair_length: 2,
    cl_crosshair_thickness: 2,
    cl_crosshair_gap: 1,
    cl_crosshair_drawoutline: 0,
  });

  it("matches the pixel-verified case", () => {
    expect(crosshairShapes(PROVEN, 960, 540, 1)).toEqual({
      rects: [
        [959, 537, 2, 2], // top
        [959, 541, 2, 2], // bottom
        [957, 539, 2, 2], // left
        [961, 539, 2, 2], // right
      ],
      arcs: [],
      thickness: 2,
    });
  });

  it("scales with the canvas, adds the dot, drops the top bar in T style", () => {
    const { rects } = crosshairShapes({ ...PROVEN, cl_crosshairdot: true, cl_crosshair_t: true }, 0, 0, 3);
    expect(rects).toEqual([
      [-3, 3, 6, 6],
      [-9, -3, 6, 6],
      [3, -3, 6, 6],
      [-3, -3, 6, 6],
    ]);
  });

  it("keeps one pixel as the minimum thickness and never a negative radius", () => {
    expect(crosshairShapes({ ...PROVEN, cl_crosshair_thickness: 0 }, 0, 0, 1).thickness).toBe(1);
    const circle = crosshairShapes({ ...PROVEN, cl_crosshairstyle: 1, cl_crosshair_gap: -40 }, 0, 0, 1);
    expect(circle.arcs[0][0]).toBe(0);
  });
});

const at = (changes: Partial<Config>) => crosshairShapes(config(changes), 0, 0, 1);

describe("crosshair styles", () => {
  // Regression: style 7, the game default, had only the arcs, so the T switch did nothing.
  it("draws the cross and the arcs in the dynamic quadrant, and the T drops its top bar", () => {
    const quadrant = at({ cl_crosshairstyle: 7 });
    expect(quadrant.rects).toEqual(at({ cl_crosshairstyle: 4 }).rects);
    expect(quadrant.arcs).toHaveLength(4);
    const t = at({ cl_crosshairstyle: 7, cl_crosshair_t: true });
    expect(t.rects).toEqual(quadrant.rects.slice(1));
    expect(t.arcs).toEqual(quadrant.arcs);
  });

  it("sizes the static circle, square and quadrant from gap and thickness, never from the length", () => {
    const circle = at({ cl_crosshairstyle: 3 });
    // outer radius gap + thickness, ring thickness - 1
    expect(circle.thickness).toBe(1);
    expect(circle.arcs[0][0] + circle.thickness / 2).toBe(6);
    // four bars around a hole of twice the gap
    expect(at({ cl_crosshairstyle: 8 }).rects).toEqual([
      [-6, -6, 12, 2],
      [-6, 4, 12, 2],
      [-6, -6, 2, 12],
      [4, -6, 2, 12],
    ]);
    for (const style of [1, 3, 8, 9])
      expect(at({ cl_crosshairstyle: style, cl_crosshair_length: 50 })).toEqual(at({ cl_crosshairstyle: style }));
  });
});

describe("magnifier", () => {
  // Regression: with a fixed zoom it was empty from length 128 or gap 64 up.
  it.each([
    {},
    { cl_crosshair_length: 128 },
    { cl_crosshair_length: 255, cl_crosshair_gap: 128 },
    { cl_crosshair_gap: 64 },
    { cl_crosshairstyle: 3, cl_crosshair_gap: 128 },
    { cl_crosshairstyle: 8, cl_crosshair_gap: 128, cl_crosshair_thickness: 32 },
    { cl_crosshairstyle: 9, cl_crosshair_thickness: 32 },
  ])("fits the whole crosshair: %o", (changes) => {
    const c = config(changes);
    const k = magnifierZoom(c, 192);
    const { rects, arcs, thickness } = crosshairShapes(c, 96, 96, k, 2);
    for (const [x, y, w, h] of rects) {
      expect(Math.min(x, y)).toBeGreaterThanOrEqual(0);
      expect(Math.max(x + w, y + h)).toBeLessThanOrEqual(192);
    }
    for (const [radius] of arcs) expect(radius + thickness / 2).toBeLessThanOrEqual(96);
    // and uses the room it has
    const reach = Math.max(...rects.map(([x, , w]) => x + w - 96), ...arcs.map(([radius]) => radius));
    expect(reach).toBeGreaterThanOrEqual(40);
  });

  it("zooms a lone dot in further than the default crosshair", () => {
    expect(magnifierZoom(config({ cl_crosshairstyle: 6 }), 192)).toBeGreaterThan(magnifierZoom(config(), 192));
  });

  it("zooms further in a bigger canvas, and the same as before in the default one", () => {
    expect(magnifierZoom(config({ cl_crosshairstyle: 6 }), 192)).toBe(16);
    expect(magnifierZoom(config(), 576)).toBeGreaterThan(magnifierZoom(config(), 192));
  });
});

describe("radar geometry", () => {
  const { radar } = data;

  it("keeps the player in the middle when always centered, and the map centre otherwise", () => {
    expect(radarGeometry(config(), 30).place(radar.player)).toEqual(radar.player);
    const fixed = radarGeometry(config({ cl_radar_always_centered: false }), 30);
    expect(fixed.place(radar.center)).toEqual(radar.player);
  });

  it("zooms relative to the captured 0.7 scale", () => {
    const geometry = radarGeometry(config({ cl_radar_scale: 0.35, cl_radar_rotate: false }), 0);
    expect(geometry.zoom).toBeCloseTo(0.5);
    const [x, y] = geometry.place(radar.a);
    const full = radarGeometry(config({ cl_radar_rotate: false }), 0).place(radar.a);
    expect(x - radar.player[0]).toBeCloseTo((full[0] - radar.player[0]) / 2);
    expect(y - radar.player[1]).toBeCloseTo((full[1] - radar.player[1]) / 2);
  });

  it("puts bombsite A where the capture of the scoreboard radar has it", () => {
    const [x, y] = radarGeometry(config(), 40, true).place(radar.a);
    expect(Math.abs(x - 163)).toBeLessThan(1.5);
    expect(Math.abs(y - 222)).toBeLessThan(1.5);
  });

  it("turns the map against the player, or keeps north up", () => {
    expect(radarGeometry(config(), 90).angle).toBe(-90);
    expect(radarGeometry(config({ cl_radar_rotate: false }), 90).angle).toBe(-radar.rotation);
    const [x, y] = radarGeometry(config({ cl_radar_scale: 0.7 }), -90).place([radar.player[0] + 10, radar.player[1]]);
    expect(x).toBeCloseTo(radar.player[0]);
    expect(y).toBeCloseTo(radar.player[1] + 10);
  });
});

const images = (root: ParentNode) =>
  [...root.querySelectorAll("image")].map((image) => image.getAttribute("href") ?? "");
const rows = (mode: number) =>
  ({
    cl_hud_telemetry_frametime_show: mode,
    cl_hud_telemetry_ping_show: mode,
    cl_hud_telemetry_net_misdelivery_show: mode,
  }) satisfies Partial<Config>;
const text = () => screen.queryByTestId("telemetry")?.textContent ?? "";
const bad = () => [...document.querySelectorAll("[data-bad]")].map((item) => item.textContent?.trim());

const squareRadar = () => screen.getByTestId("radar-map").getAttribute("data-square");

describe.each(TEST_LANGUAGES)("HUD (%s)", (language) => {
  const hud = (changes: Partial<Config> = {}, scoreboard = false, poor = false) => {
    setTestLanguage(language);
    return render(<Hud c={config(changes)} width={1920} yaw={0} scoreboard={scoreboard} poor={poor} />);
  };

  const transform = (more: Partial<Config>) => {
    const view = hud(more);
    const value = screen.getByTestId("radar-layer").getAttribute("transform");
    view.unmount();
    return value;
  };
  const look = (mode: number) => {
    const view = hud({ cl_teammate_colors_show: mode });
    const marks = screen.getAllByTestId("radar-teammate");
    const avatars = screen.getAllByTestId("teammate-avatar");
    const result = {
      marks: marks.map((mark) => mark.querySelector("circle")!.getAttribute("fill")),
      frames: avatars.map((avatar) => avatar.querySelector("[stroke]")!.getAttribute("stroke")),
      letters: [marks, avatars].map((group) => group.map((item) => item.textContent).join("")),
      own: screen.getByTestId("avatar").textContent,
    };
    view.unmount();
    return result;
  };
  const money = (color: number) => {
    const view = hud({ cl_hud_color: color });
    const fill = screen.getByTestId("money").querySelector("rect")!.getAttribute("fill");
    view.unmount();
    return fill;
  };
  const decimal = (value: string) => (language === "en" ? value : value.replace(".", ","));

  const radarOf = (changes: Partial<Config>, scoreboard: boolean) => {
    const drawn = hud(changes, scoreboard);
    const map = drawn.getByTestId("radar-layer").getAttribute("transform");
    const panel = drawn.getByTestId("radar-panel").getAttribute("opacity");
    const mates = drawn.getAllByTestId("radar-teammate").length;
    drawn.unmount();
    return { map, panel, mates };
  };

  it("writes the place name in the app's language, never the Portuguese picture in English", () => {
    const { container } = hud();
    const picture = images(container).some((href) => /\/name(-fixed)?\.webp/.test(href));
    expect(picture).toBe(language === "pt-BR");
    expect(screen.queryByText("Bombsite A") !== null).toBe(language === "en");
  });

  it("turns the avatar tile's C4 into a transparent icon, and hides the avatar for the player count", () => {
    const { unmount } = hud();
    const icon = screen.getByTestId("avatar-c4");
    // Regression: the icon sat on a black box.
    expect(screen.getByTestId("avatar").querySelector('[fill="#000"]')).toBeNull();
    expect(icon.querySelector("rect")).toHaveAttribute("mask", "url(#hud-avatar-c4)");
    unmount();
    hud({ cl_teamcounter_playercount_instead_of_avatars: true });
    expect(screen.queryByTestId("avatar")).not.toBeInTheDocument();
  });

  it("shows only the held weapon and the C4 without the fixed inventory", () => {
    const { container, unmount } = hud();
    expect(container.querySelector("#hud-held")).toBeNull();
    expect(container.querySelector("#hud-dim")).not.toBeNull();
    unmount();
    const off = hud({ cl_showloadout: false });
    expect(off.container.querySelectorAll("#hud-held rect")).toHaveLength(2);
    expect(off.container.querySelector("#hud-dim")).toBeNull();
    expect(off.getByTestId("weapons").querySelectorAll("circle")).toHaveLength(4);
  });

  it("draws the square radar always, or only with the scoreboard open", () => {
    const open = hud({}, true);
    expect(squareRadar()).toBe("true");
    open.unmount();
    const always = hud({ cl_radar_square_always: true });
    expect(squareRadar()).toBe("true");
    always.unmount();
    hud({ cl_radar_square_with_scoreboard: false }, true);
    expect(squareRadar()).toBeNull();
  });

  // Regression: on the owner's capture the scoreboard radar shows the whole map, north up.
  it("frames the whole map with the scoreboard open, whatever the radar options, but keeps the opacity", () => {
    const options = { cl_radar_scale: 1, cl_radar_always_centered: false, cl_hud_radar_background_alpha: 0 };
    const plain = radarOf({}, true);
    expect(radarOf(options, true)).toEqual({ ...plain, panel: "0", mates: 4 });
    expect(radarOf({ ...options, cl_radar_square_always: true }, true).map).toBe(plain.map);
    // Closed, or without the scoreboard option, the square radar follows the options.
    expect(radarOf({ ...options, cl_radar_square_always: true }, false).map).toBe(radarOf(options, false).map);
    const without = { ...options, cl_radar_square_always: true, cl_radar_square_with_scoreboard: false };
    expect(radarOf(without, true).map).toBe(radarOf(options, false).map);
  });

  // Regression: a coloured place name was painted flat and vanished over the palm trees.
  it("adds the place name to the scenery like the game, except in the captured team colour", () => {
    const coloured = hud({ cl_hud_color: 12 });
    expect(screen.getByTestId("place")).toHaveAttribute("style", expect.stringContaining("plus-lighter"));
    coloured.unmount();
    hud();
    expect(screen.getByTestId("place")).not.toHaveAttribute("style");
  });

  it("fades the radar background with its opacity", () => {
    hud({ cl_hud_radar_background_alpha: 0 });
    expect(screen.getByTestId("radar-panel")).toHaveAttribute("opacity", "0");
  });

  // Regression: the square radar was a fixed picture that ignored all of these.
  it.each([
    { cl_radar_scale: 0.35 },
    { cl_radar_always_centered: false },
    { cl_radar_rotate: false },
  ] satisfies Partial<Config>[])("moves the square radar's map like the round one: %o", (changes) => {
    const square = transform({ ...changes, cl_radar_square_always: true });
    expect(square).toBe(transform(changes));
    expect(square).not.toBe(transform({ cl_radar_square_always: true }));
  });

  it("fades the square radar too, and blurs the scenery behind it only when asked", () => {
    const off = hud({
      cl_radar_square_always: true,
      cl_hud_radar_background_alpha: 0,
      cl_hud_radar_blur_background: false,
    });
    expect(screen.getByTestId("radar-panel")).toHaveAttribute("opacity", "0");
    expect(screen.queryByTestId("radar-blur")).not.toBeInTheDocument();
    off.unmount();
    hud({ cl_radar_square_always: true });
    expect(screen.getByTestId("radar-blur")).toBeInTheDocument();
  });

  // Regression: the option removed the avatar and showed no number.
  it("puts the two player counts beside the timer in place of the avatars and the small counts", () => {
    const { container } = hud({ cl_teamcounter_playercount_instead_of_avatars: true });
    const alive = language === "en" ? "alive" : "vivos";
    expect(screen.getByTestId("count-ct")).toHaveTextContent(`3${alive}`);
    expect(screen.getByTestId("count-t")).toHaveTextContent(`5${alive}`);
    expect(screen.queryAllByTestId("teammate-avatar")).toHaveLength(0);
    expect(container.querySelector('[data-testid^="alive-"]')).toBeNull();
  });

  // Regression: teammate colours and letters changed nothing.
  it("paints teammates in the team colour, in their own colours, and adds the letters", () => {
    const [team, colors, letters] = [0, 1, 2].map(look);
    expect(new Set([...team.marks, ...team.frames]).size).toBe(1);
    expect(new Set(colors.marks).size).toBe(4);
    expect(colors.frames).toEqual(colors.marks);
    expect(colors.letters).toEqual(["", ""]);
    expect(letters).toEqual({ ...colors, letters: ["BYOP", "BYOP"], own: "G" });
  });

  it("never paints the teammate HUD colour like the team colour", () => {
    expect(new Set(Array.from({ length: 13 }, (_, i) => money(i))).size).toBe(13);
  });

  describe("telemetry", () => {
    it("is hidden at 0 and shown at 2, whatever the conditions", () => {
      const hidden = hud(rows(0), false, true);
      expect(text()).toBe("");
      hidden.unmount();
      hud(rows(2));
      expect(text()).toContain("144FPS");
      expect(text()).toContain("19 ping");
      expect(text()).toContain(decimal("0.0%"));
      expect(bad()).toEqual([]);
    });

    it("appears at 1 only in bad conditions, with the bad values marked", () => {
      const good = hud(rows(1));
      expect(text()).toBe("");
      good.unmount();
      hud(rows(1), false, true);
      const max = language === "en" ? "Max 112.4ms" : "Máx. 112,4ms";
      expect(bad()).toEqual([max, "148 ping", `↑ ${decimal("3.1%")}`]);
    });

    it("shows each reading on its own", () => {
      hud({ ...rows(0), cl_hud_telemetry_ping_show: 2 });
      expect(text()).toBe("19 ping");
    });
  });

  it("glows only around the held weapon", () => {
    const off = hud();
    expect(screen.queryByTestId("rarity-glow")).not.toBeInTheDocument();
    off.unmount();
    for (const cl_showloadout of [true, false]) {
      const view = hud({ cl_weapon_selection_rarity_color: true, cl_showloadout });
      expect(screen.getByTestId("weapons")).toContainElement(screen.getByTestId("rarity-glow"));
      view.unmount();
    }
  });
});
