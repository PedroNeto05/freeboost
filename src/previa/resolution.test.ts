import { describe, expect, it } from "vitest";
import { DEFAULTS } from "./config";
import { scaleCrosshair } from "./resolution";

describe("crosshair resolution", () => {
  const config = {
    ...DEFAULTS,
    cl_crosshair_length: 2,
    cl_crosshair_thickness: 2,
    cl_crosshair_gap: -3,
    cl_crosshair_drawoutline: 1,
  };

  it.each([
    [720, 1440, 4, -6],
    [1080, 960, 2, -3],
    [1080, 768, 1, -2],
  ])("scales counts from %i to %i lines, including negative gap", (authored, target, size, gap) => {
    expect(scaleCrosshair(config, target, authored)).toMatchObject({
      cl_crosshair_length: size,
      cl_crosshair_thickness: size,
      cl_crosshair_gap: gap,
      cl_crosshair_drawoutline: 1,
    });
  });

  it("defaults to 1080 lines and clamps thickness after rounding", () => {
    expect(scaleCrosshair(config, 1080)).toEqual(config);
    expect(scaleCrosshair(config, 768)).toEqual(scaleCrosshair(config, 768, 1080));
    expect(scaleCrosshair({ ...config, cl_crosshair_thickness: 0 }, 720).cl_crosshair_thickness).toBe(1);
    expect(scaleCrosshair(config, 720, 2160).cl_crosshair_thickness).toBe(1);
  });

  it("rounds halves away from zero and never loses a size that was set", () => {
    const at720 = (gap: number, length = 1) =>
      scaleCrosshair({ ...config, cl_crosshair_gap: gap, cl_crosshair_length: length }, 720, 1440);
    expect(at720(-5).cl_crosshair_gap).toBe(-3); // -2.5: Math.round daria -2
    expect(at720(5).cl_crosshair_gap).toBe(3);
    expect(at720(0, 0)).toMatchObject({ cl_crosshair_gap: 0, cl_crosshair_length: 0 });
    const tiny = scaleCrosshair(
      { ...config, cl_crosshair_gap: 1, cl_crosshair_length: 1, cl_crosshair_thickness: 1 },
      480,
      2160,
    );
    expect(tiny).toMatchObject({ cl_crosshair_gap: 1, cl_crosshair_length: 1, cl_crosshair_thickness: 1 });
    expect(scaleCrosshair({ ...config, cl_crosshair_gap: -1 }, 480, 2160).cl_crosshair_gap).toBe(-1);
  });
});
