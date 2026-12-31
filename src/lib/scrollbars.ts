// Scrollbars are invisible at rest and show only while something is being scrolled (colours in src/index.css).
// One passive capture-phase listener marks the element; no React state, so scrolling never re-renders.

export const SCROLLING_ATTR = "data-scrolling";
/** How long the scrollbar stays after the last scroll event. */
export const SCROLLBAR_HIDE_DELAY = 800;

/** Starts marking scrolled elements; returns the cleanup. */
export function trackScrollbars(doc: Document = document): () => void {
  const timers = new Map<Element, number>();
  // A pointer held down may be dragging a thumb: while it is, nothing scrolled gets hidden.
  let pressed = false;

  const unmark = (element: Element) => {
    timers.delete(element);
    element.removeAttribute(SCROLLING_ATTR);
  };
  const schedule = (element: Element) => {
    window.clearTimeout(timers.get(element));
    timers.set(element, pressed ? 0 : window.setTimeout(() => unmark(element), SCROLLBAR_HIDE_DELAY));
  };

  const onScroll = (event: Event) => {
    const element = event.target instanceof Element ? event.target : doc.documentElement;
    element.setAttribute(SCROLLING_ATTR, "");
    schedule(element);
  };
  const onPress = () => {
    pressed = true;
  };
  const onRelease = () => {
    if (!pressed) return;
    pressed = false;
    for (const element of timers.keys()) schedule(element);
  };
  // Releasing over a native scrollbar may send no `pointerup`: a move with no button held also releases.
  const onMove = (event: PointerEvent) => {
    if (event.buttons === 0) onRelease();
  };

  const options = { capture: true, passive: true };
  const listeners = [
    ["scroll", onScroll],
    ["pointerdown", onPress],
    ["pointerup", onRelease],
    ["pointercancel", onRelease],
    ["pointermove", onMove],
  ] as const;
  for (const [type, listener] of listeners) doc.addEventListener(type, listener as EventListener, options);
  window.addEventListener("blur", onRelease);

  return () => {
    for (const [type, listener] of listeners) doc.removeEventListener(type, listener as EventListener, options);
    window.removeEventListener("blur", onRelease);
    for (const [element, timer] of timers) {
      window.clearTimeout(timer);
      unmark(element);
    }
  };
}
