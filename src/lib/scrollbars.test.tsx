/// <reference types="node" />
// jsdom has no layout and paints no scrollbar: these tests cover the marking (which element, for how long) and the
// cleanup. Colours, the reserved gutter and dragging a native thumb can only be checked in the real window.
import { readFileSync } from "node:fs";
import { render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "@/App";
import { mockTauri } from "@/test/tauri";
import { bootMocks } from "@/test/boot";
import { renderWithProviders } from "@/test/render";
import { SCROLLBAR_HIDE_DELAY, SCROLLING_ATTR, trackScrollbars } from "./scrollbars";

const scroll = (element: Element) => element.dispatchEvent(new Event("scroll"));
const pointer = (element: Element, type: string, buttons = 0) =>
  element.dispatchEvent(new MouseEvent(type, { bubbles: true, buttons }));

const shown = (element: Element) => element.hasAttribute(SCROLLING_ATTR);

describe("scrollbars shown only while scrolling", () => {
  let stop!: () => void;
  let first: HTMLElement;
  let second: HTMLElement;

  beforeEach(() => {
    vi.useFakeTimers();
    const { container } = render(
      <>
        <div />
        <div />
      </>,
    );
    [first, second] = [...container.querySelectorAll<HTMLElement>("div")];
    stop = trackScrollbars();
  });

  afterEach(() => {
    stop();
    vi.useRealTimers();
  });

  it("is hidden at rest, shown on scroll and hidden again after the delay", () => {
    expect(shown(first)).toBe(false);
    scroll(first);
    expect(shown(first)).toBe(true);
    vi.advanceTimersByTime(SCROLLBAR_HIDE_DELAY - 1);
    expect(shown(first)).toBe(true);
    vi.advanceTimersByTime(1);
    expect(shown(first)).toBe(false);
  });

  it("stays while the scrolling continues", () => {
    for (let i = 0; i < 3; i++) {
      scroll(first);
      vi.advanceTimersByTime(SCROLLBAR_HIDE_DELAY - 100);
    }
    expect(shown(first)).toBe(true);
    vi.advanceTimersByTime(100);
    expect(shown(first)).toBe(false);
  });

  it("times two elements on their own", () => {
    scroll(first);
    vi.advanceTimersByTime(500);
    scroll(second);
    vi.advanceTimersByTime(300);
    expect([shown(first), shown(second)]).toEqual([false, true]);
    vi.advanceTimersByTime(500);
    expect(shown(second)).toBe(false);
  });

  it.each(["pointerup", "pointercancel", "pointermove"])("stays while a drag pauses, until %s", (release) => {
    pointer(first, "pointerdown", 1);
    scroll(first);
    vi.advanceTimersByTime(SCROLLBAR_HIDE_DELAY * 3);
    expect(shown(first)).toBe(true);
    pointer(first, release);
    vi.advanceTimersByTime(SCROLLBAR_HIDE_DELAY);
    expect(shown(first)).toBe(false);
  });

  it("removes the marks, timers and listeners on cleanup", () => {
    scroll(first);
    stop();
    expect(shown(first)).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
    scroll(first);
    expect(shown(first)).toBe(false);
  });
});

describe("scrollbars in the app", () => {
  it("marks the page that scrolls", () => {
    mockTauri(bootMocks());
    renderWithProviders(<App />);
    const page = document.querySelector("[data-page-scroll]")!;
    scroll(page);
    expect(page).toHaveAttribute(SCROLLING_ATTR);
  });

  it("colours them only while scrolling, keeping the reserved space", () => {
    // Read from disk: vitest serves imported CSS as an empty module.
    const css = readFileSync("src/index.css", "utf8");
    expect(css).toContain("scrollbar-color: transparent transparent;");
    expect(css).toMatch(/\[data-scrolling\] \{\s+scrollbar-color: var\(--control-border\) transparent;/);
  });
});
