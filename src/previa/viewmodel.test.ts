import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createViewmodel, focal } from "./viewmodel";

const ogl = vi.hoisted(() => ({
  renders: [] as { pass: number; focalNow: number; offset: number[]; mirror: number; feather: number }[],
  lose: vi.fn<() => void>(),
}));

vi.mock("ogl", () => {
  class Renderer {
    dpr = 1;
    gl = {
      COLOR_BUFFER_BIT: 0,
      ONE: 1,
      ONE_MINUS_SRC_ALPHA: 2,
      clearColor: () => {},
      clear: () => {},
      deleteTexture: () => {},
      getExtension: () => ({ loseContext: ogl.lose }),
    };
    setSize() {}
    render({ scene }: { scene: { program: Program } }) {
      const u = scene.program.uniforms;
      ogl.renders.push({
        pass: u.pass.value as number,
        focalNow: u.focalNow.value as number,
        offset: u.offset.value as number[],
        mirror: u.mirrorScreen.value as number,
        feather: u.feather.value as number,
      });
    }
  }
  class Program {
    uniforms: Record<string, { value: unknown }>;
    constructor(_: unknown, options: { uniforms: Record<string, { value: unknown }> }) {
      this.uniforms = options.uniforms;
    }
    setBlendFunc() {}
    remove() {}
  }
  class Geometry {
    remove() {}
  }
  class Mesh {
    program: Program;
    constructor(_: unknown, options: { program: Program }) {
      this.program = options.program;
    }
  }
  class Texture {
    image: unknown = {}; // already loaded
    texture = {};
  }
  return { Renderer, Program, Geometry, Mesh, Texture };
});

const DEFAULT = { fov: 60, x: 1, y: 1, z: -1, left: false };
let frames: FrameRequestCallback[] = [];
const flush = () => frames.splice(0).forEach((frame) => frame(0));

beforeEach(() => {
  frames = [];
  ogl.renders.length = 0;
  ogl.lose.mockClear();
  vi.stubGlobal("requestAnimationFrame", (frame: FrameRequestCallback) => frames.push(frame));
  vi.stubGlobal("cancelAnimationFrame", () => (frames = []));
});

const made: ReturnType<typeof createViewmodel>[] = [];
const create = () => {
  made.push(createViewmodel(document.createElement("canvas")));
  return made[made.length - 1];
};
// The visibility listener lives on the document: each test leaves none behind.
afterEach(() => made.splice(0).forEach((viewmodel) => viewmodel.dispose()));

describe("viewmodel", () => {
  it("uses the game's horizontal FOV on a 4:3 screen", () => {
    expect(focal(90)).toBeCloseTo(720);
    expect(focal(60)).toBeCloseTo(1247.08, 1);
    expect(focal(68)).toBeLessThan(focal(60));
  });

  it("asks for no frame while nothing changes", () => {
    create().update(DEFAULT);
    expect(frames).toHaveLength(0);
  });

  it("draws once per frame, however many changes arrive", () => {
    const viewmodel = create();
    viewmodel.update({ ...DEFAULT, fov: 61 });
    viewmodel.update({ ...DEFAULT, fov: 68, x: 2.5, y: -2, z: 2, left: true });
    expect(frames).toHaveLength(1);
    flush();
    // Three passes of one drawing, with the last values.
    expect(ogl.renders.map((r) => r.pass)).toEqual([0, 1, 2]);
    expect(ogl.renders[2]).toEqual({ pass: 2, focalNow: focal(68), offset: [2.5, -2, 2], mirror: 1, feather: 1 });
  });

  it("is the capture itself at the default position", () => {
    create().resize(960, 540);
    flush();
    expect(ogl.renders[2]).toMatchObject({ offset: [1, 1, -1], mirror: 0, feather: 0 });
  });

  it("does not draw with the tab hidden, and releases the context when disposed", () => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    const viewmodel = create();
    viewmodel.update({ ...DEFAULT, fov: 65 });
    expect(frames).toHaveLength(0);
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
    expect(frames).toHaveLength(1);
    viewmodel.dispose();
    expect(ogl.lose).toHaveBeenCalled();
    viewmodel.update({ ...DEFAULT, fov: 66 });
    expect(frames).toHaveLength(0);
  });
});
