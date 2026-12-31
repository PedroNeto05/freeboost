import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/lib/i18n";
import { useSettings } from "@/stores/settings";
import { DEFAULTS } from "./config";
import { Preview } from "./preview";
import type { PreviewScreen } from "./preview";

const weapon = vi.hoisted(() => ({ updates: 0, resizes: 0, made: 0 }));
vi.mock("./viewmodel", () => ({
  STILL: { url: "still.webp", x: 0, y: 0, w: 1, h: 1 },
  createViewmodel: () => {
    weapon.made++;
    return { update: () => weapon.updates++, resize: () => weapon.resizes++, dispose: () => {} };
  },
}));

let painted = 0;

beforeEach(() => {
  painted = 0;
  Object.assign(weapon, { updates: 0, resizes: 0, made: 0 });
  useSettings.getState().set({ magnifierAt: null, magnifierSize: null });
  const context = new Proxy({}, { get: () => () => painted++, set: () => true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation((() => context) as never);
});

/** jsdom has no layout: a 802x452 preview (1px border) at (100, 50) with a 100px magnifier inside it. */
async function open(screenName: PreviewScreen = "16:9") {
  const view = render(
    <Preview config={DEFAULTS} screen={screenName} yaw={0} scoreboard={false} poor={false} magnifier />,
  );
  await act(() => vi.dynamicImportSettled());
  const lens = screen.getByRole("button", { name: i18n.t("games:setup.preview.magnifier") });
  const area = lens.parentElement!;
  Object.defineProperties(area, {
    clientWidth: { value: 800 },
    clientHeight: { value: 450 },
    clientLeft: { value: 1 },
    clientTop: { value: 1 },
  });
  area.getBoundingClientRect = () => new DOMRect(100, 50, 802, 452);
  lens.getBoundingClientRect = () => new DOMRect(793, 132, 100, 100);
  return { ...view, lens };
}

const at = () => useSettings.getState().magnifierAt;
const stored = () => JSON.parse(localStorage.getItem("freeboost-settings")!).state.magnifierAt;
const pointer = (x: number, y: number) => ({ button: 0, pointerId: 1, clientX: x, clientY: y });

function drag(lens: HTMLElement, x: number, y: number) {
  // Grabbed at its centre.
  fireEvent.pointerDown(lens, pointer(843, 182));
  fireEvent.pointerMove(lens, pointer(x, y));
  fireEvent.pointerUp(lens, pointer(x, y));
}

const size = () => useSettings.getState().magnifierSize;
const storedSize = () => JSON.parse(localStorage.getItem("freeboost-settings")!).state.magnifierSize;
const corner = (lens: HTMLElement, index: number) => lens.querySelector<HTMLElement>(`[data-corner="${index}"]`)!;

/** Pulls a corner of the lens by (dx, dy), from the very corner. */
function pull(lens: HTMLElement, index: number, dx: number, dy: number) {
  const rect = lens.getBoundingClientRect();
  const x = index % 2 ? rect.right : rect.left;
  const y = index > 1 ? rect.bottom : rect.top;
  fireEvent.pointerDown(corner(lens, index), pointer(x, y));
  fireEvent.pointerMove(lens, pointer(x + dx, y + dy));
  fireEvent.pointerUp(lens, pointer(x + dx, y + dy));
}

/** Where a saved size and place put the lens, in the 800x450 inside of the preview. */
function box() {
  const side = size()! * 450;
  const left = at()!.x * (800 - side);
  const top = at()!.y * (450 - side);
  return { left, top, right: left + side, bottom: top + side, side };
}

describe("crosshair magnifier size", () => {
  it.each([
    { index: 0, out: [-40, -40], fixed: ["right", "bottom"] },
    { index: 1, out: [40, -40], fixed: ["left", "bottom"] },
    { index: 2, out: [-40, 40], fixed: ["right", "top"] },
    { index: 3, out: [40, 40], fixed: ["left", "top"] },
  ] as const)("pulls corner $index keeping the opposite one still", async ({ index, out, fixed }) => {
    const { lens } = await open();
    // Away from the edges: inside the border it spans 399..499 by 131..231.
    lens.getBoundingClientRect = () => new DOMRect(500, 182, 100, 100);
    pull(lens, index, out[0], out[1]);
    const side = 100 + (Math.abs(out[0]) + Math.abs(out[1])) / 2;
    expect(box().side).toBeCloseTo(side);
    for (const edge of fixed) expect(box()[edge]).toBeCloseTo({ left: 399, top: 131, right: 499, bottom: 231 }[edge]);
    expect(storedSize()).toBe(size());
    expect(stored()).toEqual(at());
  });

  it("stops at 64px and at half the preview height", async () => {
    const { lens } = await open();
    pull(lens, 2, 500, -500);
    expect(box().side).toBeCloseTo(64);
    pull(lens, 2, -900, 900);
    expect(box().side).toBeCloseTo(225);
  });

  // Regression: the size stopped at the room left on the pulled side, so at the default place (1% from the right)
  // the bottom right corner barely grew.
  it("is pushed inwards at the edge and keeps growing, then comes back without drifting", async () => {
    const { lens } = await open();
    fireEvent.pointerDown(corner(lens, 3), pointer(893, 232));
    fireEvent.pointerMove(lens, pointer(1500, 900));
    expect(lens.style.height).toBe("clamp(min(64px, 26%), 50%, 50%)");
    expect(lens.style.left).toBe("100%");
    fireEvent.pointerMove(lens, pointer(893, 232));
    fireEvent.pointerUp(lens, pointer(893, 232));
    // Where it started, inside the border: left 692, top 81, 100px.
    expect(box().side).toBeCloseTo(100);
    expect(box().left).toBeCloseTo(692);
    expect(box().top).toBeCloseTo(81);
  });

  it.each<PreviewScreen>(["16:9", "4:3", "stretched"])("grows to the maximum from any corner (%s)", async (name) => {
    const { lens } = await open(name);
    for (const index of [0, 1, 2, 3]) {
      act(() => useSettings.getState().set({ magnifierAt: null, magnifierSize: null }));
      pull(lens, index, index % 2 ? 5000 : -5000, index > 1 ? 5000 : -5000);
      expect(box().side).toBeCloseTo(225);
      expect(box().left).toBeGreaterThanOrEqual(0);
      expect(box().top).toBeGreaterThanOrEqual(0);
      expect(box().right).toBeLessThanOrEqual(800 + 1e-9);
      expect(box().bottom).toBeLessThanOrEqual(450 + 1e-9);
    }
  });

  it("keeps the limits in CSS, so they hold when the window changes", async () => {
    const { lens } = await open();
    expect(lens.style.height).toBe("");
    act(() => useSettings.getState().set({ magnifierSize: 0.4 }));
    expect(lens.style.height).toBe("clamp(min(64px, 26%), 40%, 50%)");
    expect(lens.style.maxHeight).toBe("none");
  });

  it("changes with + and -, within the limits, and leaves Ctrl to the window zoom", async () => {
    const { lens } = await open();
    fireEvent.keyDown(lens, { key: "+" });
    expect(size()).toBeCloseTo((100 + 9) / 450);
    fireEvent.keyDown(lens, { key: "-" });
    expect(size()).toBeCloseTo((100 - 9) / 450);
    expect(at()).toBeNull();
    fireEvent.keyDown(lens, { key: "-", ctrlKey: true });
    expect(size()).toBeCloseTo((100 - 9) / 450);
    lens.getBoundingClientRect = () => new DOMRect(0, 0, 224, 224);
    fireEvent.keyDown(lens, { key: "=" });
    expect(size()).toBe(0.5);
    lens.getBoundingClientRect = () => new DOMRect(0, 0, 65, 65);
    fireEvent.keyDown(lens, { key: "-" });
    expect(size()).toBeCloseTo(64 / 450);
  });

  it("goes back to the default place and size on a double click, also from a corner", async () => {
    const { lens } = await open();
    pull(lens, 2, -40, 40);
    fireEvent.doubleClick(corner(lens, 2));
    expect([at(), size(), stored(), storedSize()]).toEqual([null, null, null, null]);
    expect(lens.getAttribute("style")).toBeFalsy();
  });

  it("does not resize on a click, keeps the size when moved, and ends when the capture is lost", async () => {
    const { lens } = await open();
    pull(lens, 1, 0, 0);
    fireEvent.pointerDown(corner(lens, 1), pointer(893, 132));
    fireEvent.pointerUp(lens, pointer(893, 132));
    act(() => useSettings.getState().set({ magnifierSize: 0.3 }));
    drag(lens, 300, 200);
    expect(size()).toBe(0.3);
    fireEvent.pointerDown(corner(lens, 2), pointer(793, 232));
    fireEvent.pointerMove(lens, pointer(753, 272));
    expect(lens.style.cursor).toBe("nesw-resize");
    fireEvent(lens, new Event("lostpointercapture", { bubbles: true }));
    expect(size()).toBeCloseTo(140 / 450);
    expect(lens.style.cursor).toBe("");
    fireEvent.pointerMove(lens, pointer(600, 400));
    expect(size()).toBeCloseTo(140 / 450);
  });

  it("draws the crosshair at the shown size, one canvas pixel per screen pixel", async () => {
    const observed = new Map<Element, ResizeObserverCallback>();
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
    vi.stubGlobal("devicePixelRatio", 1.5);
    const { lens } = await open();
    const canvas = lens.querySelector("canvas")!;
    expect(canvas.width).toBe(140);
    act(() => observed.get(lens)!([{ contentRect: { width: 223 } } as ResizeObserverEntry], null!));
    expect(canvas.width).toBe(334);
    expect(canvas.height).toBe(334);
    expect(parseFloat(canvas.style.width) * 1.5).toBeCloseTo(334);
  });

  it("resizes without redrawing the weapon or the HUD", async () => {
    const { lens, container } = await open();
    const hud = () => container.querySelector("[data-testid=hud]")!.innerHTML;
    const before = { ...weapon, painted, hud: hud() };
    pull(lens, 2, -40, 40);
    fireEvent.keyDown(lens, { key: "+" });
    // jsdom does not lay out, so not even the magnifier canvas changes here.
    expect({ ...weapon, painted, hud: hud() }).toEqual(before);
  });

  it.each([0, -1, 2, "big", {}])("ignores a saved size that makes no sense: %j", async (magnifierSize) => {
    localStorage.setItem("freeboost-settings", JSON.stringify({ state: { magnifierSize }, version: 0 }));
    await useSettings.persist.rehydrate();
    expect(size()).toBeNull();
  });

  it("restores a saved size", async () => {
    localStorage.setItem("freeboost-settings", JSON.stringify({ state: { magnifierSize: 0.4 }, version: 0 }));
    await useSettings.persist.rehydrate();
    expect(size()).toBe(0.4);
  });
});

describe("crosshair magnifier position", () => {
  it("starts at the default place, outside the picture's role", async () => {
    const { lens } = await open();
    expect(lens).toHaveClass("top-[1%]", "right-[1%]", "h-[26%]", "max-h-24", "cursor-grab", "touch-none");
    expect(lens.getAttribute("style")).toBeNull();
    expect(screen.getByRole("img", { name: i18n.t("games:setup.preview.label") })).not.toContainElement(lens);
  });

  it.each<PreviewScreen>(["16:9", "4:3", "stretched"])(
    "keeps the default right anchor when the preview width changes (%s)",
    async (name) => {
      const { lens } = await open(name);
      lens.parentElement!.style.width = "600px";
      expect(lens).toHaveClass("top-[1%]", "right-[1%]");
      expect(lens.style.left).toBe("");
      expect(at()).toBeNull();
    },
  );

  it.each<PreviewScreen>(["16:9", "4:3", "stretched"])(
    "is dragged anywhere, kept as a fraction of the free area and remembered (%s)",
    async (screenName) => {
      const { lens } = await open(screenName);
      // Free area 700x350: the corner goes to (175, 70) inside the border.
      drag(lens, 101 + 175 + 50, 51 + 70 + 50);
      expect(at()).toEqual({ x: 0.25, y: 0.2 });
      expect(stored()).toEqual({ x: 0.25, y: 0.2 });
      expect(lens.style.left).toBe("25%");
      expect(lens.style.top).toBe("20%");
      expect(lens.style.transform).toBe("translate(-25%, -20%)");
    },
  );

  it("stops at the edges of the preview", async () => {
    const { lens } = await open();
    drag(lens, -500, -500);
    expect(at()).toEqual({ x: 0, y: 0 });
    drag(lens, 5000, 5000);
    expect(at()).toEqual({ x: 1, y: 1 });
  });

  it("restores a saved position and resets position and size with Home", async () => {
    const { lens } = await open();
    localStorage.setItem(
      "freeboost-settings",
      JSON.stringify({ state: { magnifierAt: { x: 0.25, y: 0.3 }, magnifierSize: 0.4 }, version: 0 }),
    );
    await act(async () => useSettings.persist.rehydrate());
    expect(lens.style.left).toBe("25%");
    expect(lens.style.top).toBe("30%");
    fireEvent.keyDown(lens, { key: "Home" });
    expect([at(), size()]).toEqual([null, null]);
    expect(lens).toHaveClass("top-[1%]", "right-[1%]");
  });

  it("does not move on a click, and goes back on a double click", async () => {
    const { lens } = await open();
    fireEvent.pointerDown(lens, pointer(843, 182));
    fireEvent.pointerUp(lens, pointer(843, 182));
    expect(at()).toBeNull();
    drag(lens, 300, 200);
    expect(at()).not.toBeNull();
    fireEvent.doubleClick(lens);
    expect(at()).toBeNull();
    expect(stored()).toBeNull();
    expect(lens.getAttribute("style")).toBeFalsy();
  });

  it("moves with the arrows, within the edges", async () => {
    const { lens } = await open();
    act(() => useSettings.getState().set({ magnifierAt: { x: 0.5, y: 0.99 } }));
    fireEvent.keyDown(lens, { key: "ArrowLeft" });
    fireEvent.keyDown(lens, { key: "ArrowDown" });
    expect(at()!.x).toBeCloseTo(0.48);
    expect(at()!.y).toBe(1);
    // From the default place it starts where the magnifier is drawn.
    act(() => useSettings.getState().set({ magnifierAt: null }));
    fireEvent.keyDown(lens, { key: "ArrowUp" });
    expect(at()!.x).toBeCloseTo((793 - 101) / 700);
    expect(at()!.y).toBeCloseTo((132 - 51) / 350 - 0.02);
  });

  it("moves without redrawing the weapon, the HUD or the crosshair canvases", async () => {
    const { lens, container } = await open();
    const before = { ...weapon, painted, hud: container.querySelector("[data-testid=hud]")!.innerHTML };
    fireEvent.pointerDown(lens, pointer(843, 182));
    for (let step = 1; step <= 10; step++) fireEvent.pointerMove(lens, pointer(843 - step * 20, 182 + step * 5));
    fireEvent.pointerUp(lens, pointer(643, 232));
    fireEvent.keyDown(lens, { key: "ArrowRight" });
    expect({ ...weapon, painted, hud: container.querySelector("[data-testid=hud]")!.innerHTML }).toEqual(before);
  });

  it("ignores a saved place that makes no sense", async () => {
    localStorage.setItem(
      "freeboost-settings",
      JSON.stringify({ state: { magnifierAt: { x: 7, y: "a" } }, version: 0 }),
    );
    await useSettings.persist.rehydrate();
    expect(at()).toBeNull();
  });
});
