import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/lib/i18n";
import { type Config, DEFAULTS, type Key, NOT_IN_PREVIEW, SETTINGS } from "./config";
import { Preview, type PreviewHandle, type PreviewScreen, SCREENS } from "./preview";
import { VIEWMODEL_KEYS } from "./viewmodel-presets";

const weapon = vi.hoisted(() => ({ poses: [] as unknown[], webgl: true }));
vi.mock("./viewmodel", () => ({
  STILL: { url: "still.webp", x: 0, y: 0, w: 1, h: 1 },
  createViewmodel: () => {
    if (!weapon.webgl) throw new Error("no WebGL");
    return { update: (pose: unknown) => weapon.poses.push(pose), resize: () => {}, dispose: () => {} };
  },
}));

/** What the 2D canvases were asked to paint: calls and the styles in force. */
let painted: unknown[][] = [];

beforeEach(() => {
  painted = [];
  weapon.poses = [];
  weapon.webgl = true;
  const context = new Proxy(
    {},
    {
      get:
        (_, name) =>
        (...args: unknown[]) =>
          painted.push([name, ...args]),
      set: (_, name, value) => painted.push([name, value]) > 0,
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation((() => context) as never);
});

const exitControl = () => screen.getByRole("button", { name: i18n.t("games:setup.preview.exitFullscreen") });
const ratioGroup = () => screen.queryByRole("radiogroup", { name: i18n.t("games:setup.preview.screen") });
const ratioControl = (mode: PreviewScreen) =>
  screen.getByRole("radio", { name: mode === "stretched" ? i18n.t("games:setup.preview.stretched") : mode });
const lensLabel = () => i18n.t("games:setup.preview.magnifier");

describe("full screen preview", () => {
  let fullscreenElement: Element | null;
  const observed = new Map<Element, ResizeObserverCallback>();
  const changeFullscreen = (element: Element | null) => {
    fullscreenElement = element;
    document.dispatchEvent(new Event("fullscreenchange"));
  };
  const exit = vi.fn<() => Promise<void>>(async () => changeFullscreen(null));

  beforeEach(() => {
    fullscreenElement = null;
    exit.mockClear();
    observed.clear();
    Object.defineProperties(document, {
      fullscreenElement: { configurable: true, get: () => fullscreenElement },
      exitFullscreen: { configurable: true, value: exit },
    });
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(private callback: ResizeObserverCallback) {}
        observe(element: Element) {
          observed.set(element, this.callback);
        }
        disconnect() {}
      },
    );
  });

  afterEach(() => {
    Reflect.deleteProperty(document, "fullscreenElement");
    Reflect.deleteProperty(document, "exitFullscreen");
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  async function open(mode: PreviewScreen = "16:9", authoredHeight?: number, thickness = 4) {
    const ref = createRef<PreviewHandle>();
    const onScreenChange = vi.fn<(screen: PreviewScreen) => void>();
    const config = {
      ...DEFAULTS,
      cl_crosshairstyle: 6,
      cl_crosshair_thickness: thickness,
      cl_crosshair_drawoutline: 0,
    };
    function Fixture() {
      const [ratio, setRatio] = useState(mode);
      return (
        <>
          <button type="button" onClick={(event) => ref.current?.enterFullscreen(event.currentTarget)}>
            {i18n.t("games:setup.preview.fullscreen")}
          </button>
          <Preview
            ref={ref}
            config={config}
            screen={ratio}
            onScreenChange={(next) => {
              onScreenChange(next);
              setRatio(next);
            }}
            yaw={0}
            scoreboard={false}
            poor={false}
            magnifier
            authoredHeight={authoredHeight}
          />
        </>
      );
    }
    const view = render(<Fixture />);
    await act(() => vi.dynamicImportSettled());
    const frame = screen.getByTestId("preview");
    const trigger = screen.getByRole("button", { name: i18n.t("games:setup.preview.fullscreen") });
    const request = vi.fn<() => Promise<void>>(async () => changeFullscreen(frame));
    frame.requestFullscreen = request;
    const scene = frame.querySelector('[role="img"]')!;
    const [weaponCanvas, crosshair] = scene.querySelectorAll("canvas");
    const resize = (width: number, height = 0) =>
      act(() => {
        observed.get(frame)!([{ contentRect: { width, height } } as ResizeObserverEntry], null!);
      });
    return { ...view, trigger, request, scene, weaponCanvas, crosshair, frame, resize, onScreenChange };
  }

  it("returns to the same normal preview and restores focus when exiting with the button or Esc", async () => {
    const { trigger, request, scene, weaponCanvas, crosshair, resize, frame } = await open();
    resize(960);
    const normal = frame.style.cssText;
    expect(crosshair.height).toBe(1080);
    expect(screen.getByRole("button", { name: lensLabel() })).toBeInTheDocument();

    fireEvent.click(trigger);
    expect(request).toHaveBeenCalledOnce();
    expect(document.fullscreenElement).toBe(frame);
    resize(1920, 1080);
    expect(screen.queryByRole("button", { name: lensLabel() })).toBeNull();
    expect(scene.querySelector("canvas")).toBe(weaponCanvas);
    expect(scene.querySelectorAll("canvas")[1]).toBe(crosshair);
    fireEvent.click(exitControl());
    expect(exit).toHaveBeenCalledOnce();
    expect(trigger).toHaveFocus();
    expect(frame.style.cssText).toBe(normal);
    expect(scene).not.toHaveStyle({ width: "1920px" });
    expect(crosshair.width).toBe(1920);
    expect(crosshair.height).toBe(1080);
    expect(screen.getByRole("button", { name: lensLabel() })).toBeInTheDocument();

    fireEvent.click(trigger);
    act(() => changeFullscreen(null)); // native Esc exits first, then emits fullscreenchange
    expect(document.fullscreenElement).toBeNull();
    expect(trigger).toHaveFocus();
    expect(frame.style.cssText).toBe(normal);
    expect(crosshair.height).toBe(1080);
  });

  it("keeps the preview usable when a fullscreen request is refused", async () => {
    const { trigger, request, crosshair, resize } = await open();
    resize(960);
    request.mockRejectedValueOnce(new Error("Request denied"));
    await act(async () => fireEvent.click(trigger));
    expect(document.fullscreenElement).toBeNull();
    expect(crosshair.height).toBe(1080);
    expect(screen.getByRole("button", { name: lensLabel() })).toBeInTheDocument();
    fireEvent.click(trigger);
    exitControl();
  });

  it("switches between all three ratios with the same fullscreen canvas and game pixel sizes", async () => {
    const { trigger, frame, resize, crosshair, scene, weaponCanvas, onScreenChange } = await open();
    resize(960);
    expect(ratioGroup()).toBeNull();
    expect(screen.queryByRole("button", { name: i18n.t("games:setup.preview.exitFullscreen") })).toBeNull();
    fireEvent.click(trigger);
    resize(1920, 1080);
    expect(ratioGroup()).toBeInTheDocument();
    expect(ratioControl("16:9")).toBeChecked();
    fireEvent.click(ratioControl("16:9"));
    expect(onScreenChange).not.toHaveBeenCalled();

    for (const [mode, width, height] of [
      ["4:3", 1440, 1080],
      ["stretched", 1280, 960],
      ["16:9", 1920, 1080],
      ["4:3", 1440, 1080],
    ] as const) {
      painted = [];
      fireEvent.click(ratioControl(mode));
      expect(onScreenChange).toHaveBeenLastCalledWith(mode);
      expect(ratioControl(mode)).toBeChecked();
      expect(document.fullscreenElement).toBe(frame);
      expect(exit).not.toHaveBeenCalled();
      const [currentWeapon, currentCrosshair] = scene.querySelectorAll("canvas");
      expect(currentWeapon).toBe(weaponCanvas);
      expect(currentCrosshair).toBe(crosshair);
      expect(crosshair.width).toBe(width);
      expect(crosshair.height).toBe(height);
      expect(painted).toContainEqual(["fillRect", width / 2 - 2, height / 2 - 2, 4, 4]);
      expect(scene).toHaveStyle({ width: mode === "4:3" ? "1440px" : "1920px", height: "1080px" });
      expect(crosshair.parentElement).toBe(scene);
    }

    fireEvent.click(exitControl());
    expect(ratioGroup()).toBeNull();
    expect(crosshair.height).toBe(1080);
  });

  it("hides the controls with the cursor and keeps them visible on hover or keyboard focus", async () => {
    const { trigger, frame, unmount } = await open();
    vi.useFakeTimers();
    fireEvent.click(trigger);
    const button = exitControl();
    const block = button.parentElement!;
    expect(block).toContainElement(ratioGroup());
    expect(block).not.toHaveStyle({ opacity: "0" });
    act(() => vi.advanceTimersByTime(2000));
    expect(block).toHaveStyle({ opacity: "0", pointerEvents: "none" });
    expect(frame).toHaveStyle({ cursor: "none" });
    fireEvent.pointerMove(frame);
    expect(block).not.toHaveStyle({ opacity: "0" });
    expect(frame).not.toHaveStyle({ cursor: "none" });
    fireEvent.pointerEnter(block);
    act(() => vi.advanceTimersByTime(5000));
    expect(block).not.toHaveStyle({ opacity: "0" });
    fireEvent.pointerLeave(block);
    act(() => vi.advanceTimersByTime(2000));
    expect(block).toHaveStyle({ opacity: "0" });
    // jsdom does not model the browser's keyboard and pointer focus heuristics.
    const ratio = ratioControl("16:9");
    ratio.setAttribute("data-keyboard-focus", "");
    const query = block.querySelector.bind(block);
    vi.spyOn(block, "querySelector").mockImplementation((selector: string) =>
      query(selector === ":focus-visible" ? "[data-keyboard-focus]:focus" : selector),
    );
    fireEvent.keyDown(document, { key: "Tab" });
    expect(ratio).toHaveFocus();
    act(() => vi.advanceTimersByTime(2000));
    expect(block).not.toHaveStyle({ opacity: "0" });
    act(() => ratio.blur());
    act(() => vi.advanceTimersByTime(2000));
    expect(block).toHaveStyle({ opacity: "0" });
    fireEvent.pointerMove(frame);
    fireEvent.click(button);
    expect(block).not.toBeInTheDocument();
    fireEvent.click(trigger);
    expect(exitControl().parentElement).not.toHaveStyle({ opacity: "0" });
    unmount();
    expect(document.fullscreenElement).toBeNull();
  });

  it("cycles Tab and Shift+Tab inside fullscreen while Radix handles the ratio arrows", async () => {
    const { trigger } = await open("4:3");
    const user = userEvent.setup();
    await user.click(trigger);
    await user.tab();
    expect(ratioControl("4:3")).toHaveFocus();
    await user.keyboard("{ArrowRight}");
    expect(ratioControl("stretched")).toHaveFocus();
    await user.keyboard(" ");
    expect(ratioControl("stretched")).toBeChecked();
    await user.tab();
    expect(exitControl()).toHaveFocus();
    await user.tab();
    expect(ratioControl("stretched")).toHaveFocus();
    await user.tab({ shift: true });
    expect(exitControl()).toHaveFocus();
    await user.tab({ shift: true });
    expect(ratioControl("stretched")).toHaveFocus();
  });

  it.each([
    ["16:9", 1920, 1080, 1, 1920, 1080],
    ["16:9", 2560, 1440, 1.25, 2560, 1440],
    ["16:9", 1920, 1080, 1.5, 1920, 1080],
    ["16:9", 1920, 1200, 1.25, 1920, 1080],
    ["4:3", 2560, 1440, 1.5, 1920, 1440],
    ["stretched", 1920, 1080, 1.25, 1920, 1080],
  ] as const)("fits %s in %sx%s at %sx DPI", async (mode, w, h, dpr, width, height) => {
    vi.stubGlobal("devicePixelRatio", dpr);
    const { trigger, crosshair, scene, resize } = await open(mode);
    fireEvent.click(trigger);
    painted = [];
    resize(w / dpr, h / dpr);
    expect([crosshair.width, crosshair.height]).toEqual([SCREENS[mode].width, SCREENS[mode].height]);
    expect(scene).toHaveStyle({ width: `${width / dpr}px`, height: `${height / dpr}px` });
    expect(scene).toHaveStyle({ left: `${(w - width) / (2 * dpr)}px`, top: `${(h - height) / (2 * dpr)}px` });
  });

  it("keeps the default 1080p game pixels when fullscreen displays them at 1440p", async () => {
    const { trigger, scene, crosshair, resize } = await open();
    fireEvent.click(trigger);
    resize(2560, 1440);
    expect(scene).toHaveStyle({ width: "2560px", height: "1440px" });
    expect(crosshair.width).toBe(1920);
    expect(crosshair.height).toBe(1080);
    expect(painted).toContainEqual(["fillRect", 958, 538, 4, 4]);
  });

  it("uses the imported authored height at the fixed game height", async () => {
    const { trigger, resize } = await open("16:9", 720, 2);
    fireEvent.click(trigger);
    resize(2560, 1440);
    expect(painted).toContainEqual(["fillRect", 959, 539, 3, 3]);
  });

  it("keeps a crosshair with an odd thickness on whole pixels", async () => {
    const { trigger, resize } = await open("16:9", undefined, 3);
    fireEvent.click(trigger);
    resize(1920, 1080);
    expect(painted).toContainEqual(["fillRect", 959, 539, 3, 3]);
  });

  it("uses the browser's physical pixel measurement when CSS dimensions have been rounded", async () => {
    vi.stubGlobal("devicePixelRatio", 1.25);
    const { trigger, crosshair, frame, scene } = await open("16:9", undefined, 4);
    fireEvent.click(trigger);
    act(() => {
      observed.get(frame)!(
        [
          {
            target: frame,
            contentRect: new DOMRectReadOnly(0, 0, 2047.5, 1151.5),
            borderBoxSize: [],
            contentBoxSize: [],
            devicePixelContentBoxSize: [{ inlineSize: 2560, blockSize: 1440 }],
          },
        ],
        null!,
      );
    });
    expect(crosshair.width).toBe(1920);
    expect(crosshair.height).toBe(1080);
    expect(scene).toHaveStyle({ width: "2048px", height: "1152px" });
    expect(painted).toContainEqual(["fillRect", 958, 538, 4, 4]);
  });
});

interface View {
  scoreboard?: boolean;
  poor?: boolean;
}

async function draw(changes: Partial<Config>, views: View[] = [{}]) {
  const drawings = [];
  for (const view of views) drawings.push(await drawOnce(changes, view));
  return drawings.join("\n");
}

async function drawOnce(changes: Partial<Config>, { scoreboard = false, poor = false }: View) {
  painted = [];
  weapon.poses = [];
  const view = render(
    <Preview
      config={{ ...DEFAULTS, ...changes }}
      screen="16:9"
      yaw={0}
      scoreboard={scoreboard}
      poor={poor}
      magnifier
    />,
  );
  await act(() => vi.dynamicImportSettled());
  const result = JSON.stringify([view.container.innerHTML, painted, weapon.poses.slice(-1)], (_, value: unknown) =>
    value instanceof HTMLCanvasElement ? [value.width, value.height] : value,
  );
  view.unmount();
  return result;
}

/** Where a setting only applies in some states, those states. The rest shows from the game's defaults. */
const BAD_AND_GOOD: View[] = [{ poor: true }, { poor: false }];
const STATES: Partial<Record<Key, View[]>> = {
  cl_radar_square_with_scoreboard: [{ scoreboard: true }],
  cl_hud_telemetry_frametime_show: BAD_AND_GOOD,
  cl_hud_telemetry_ping_show: BAD_AND_GOOD,
  cl_hud_telemetry_net_misdelivery_show: BAD_AND_GOOD,
};

const shown = (Object.keys(SETTINGS) as Key[]).filter((key) => !NOT_IN_PREVIEW.has(key));

describe("preview", () => {
  it("shows the same game pixels in the magnifier", async () => {
    render(<Preview config={DEFAULTS} screen="16:9" yaw={0} scoreboard={false} poor={false} magnifier />);
    await act(() => vi.dynamicImportSettled());
    const scene = screen.getByRole("img", { name: i18n.t("games:setup.preview.label") });
    const crosshair = scene.querySelectorAll("canvas")[1];
    expect(painted).toContainEqual(["imageSmoothingEnabled", false]);
    expect(painted.find(([method]) => method === "drawImage")?.[1]).toBe(crosshair);
  });

  // Regression: options that changed nothing on screen, without saying so.
  it.each(shown)("changes with %s", async (key) => {
    const setting: { default: number | boolean; min?: number; max?: number; options?: readonly number[] } =
      SETTINGS[key];
    const { default: initial, min, max, options } = setting;
    const others =
      typeof initial === "boolean" ? [!initial] : (options ?? [min!, max!]).filter((value) => value !== initial);
    const before = await draw({}, STATES[key]);
    expect(await draw({}, STATES[key])).toBe(before);
    // Styles that rest in the same shape differ only in motion: each one still differs from the default.
    for (const value of others) expect(await draw({ [key]: value }, STATES[key]), `${key} ${value}`).not.toBe(before);
  });

  it("keeps the note only on what depends on scoping, firing or moving in a match", () => {
    expect([...NOT_IN_PREVIEW].sort()).toEqual([
      "cl_crosshair_recoil",
      "cl_ironsight_dot_scale",
      "cl_ironsight_usecrosshaircolor",
      "cl_radar_scale_alternate",
      "cl_radar_scale_dynamic",
    ]);
    for (const key of VIEWMODEL_KEYS) expect(NOT_IN_PREVIEW.has(key)).toBe(false);
  });

  it.each([true, false])("says whether the weapon is a still picture (WebGL: %s)", async (webgl) => {
    weapon.webgl = webgl;
    const onStillWeapon = vi.fn<(still: boolean) => void>();
    render(
      <Preview
        config={DEFAULTS}
        screen="16:9"
        yaw={0}
        scoreboard={false}
        poor={false}
        magnifier={false}
        onStillWeapon={onStillWeapon}
      />,
    );
    await act(() => vi.dynamicImportSettled());
    expect(onStillWeapon).toHaveBeenLastCalledWith(!webgl);
  });
});
