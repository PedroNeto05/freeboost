import { describe, expect, it, vi } from "vitest";
import { cleanupTarget } from "@/test/fixtures";
import { isTargetSelected, useCleanupStore } from "./cleanup";

describe("cleanup store", () => {
  it("uses the backend default until the user picks", () => {
    const checked = cleanupTarget({ id: "temp", defaultSelected: true });
    const unchecked = cleanupTarget({ id: "recycle", defaultSelected: false });
    const { setSelected } = useCleanupStore.getState();

    expect(isTargetSelected(useCleanupStore.getState().selection, checked)).toBe(true);
    expect(isTargetSelected(useCleanupStore.getState().selection, unchecked)).toBe(false);

    setSelected("temp", false);
    setSelected("recycle", true);
    const { selection } = useCleanupStore.getState();
    expect(isTargetSelected(selection, checked)).toBe(false);
    expect(isTargetSelected(selection, unchecked)).toBe(true);
  });

  it("persists only the date of the last cleanup, never the selection", () => {
    vi.spyOn(Date, "now").mockReturnValue(1_766_000_000_000);
    const { setSelected, markCleaned } = useCleanupStore.getState();

    setSelected("recycle", true);
    markCleaned();

    expect(useCleanupStore.getState().lastCleanedAt).toBe(1_766_000_000_000);
    const saved = JSON.parse(localStorage.getItem("freeboost-cleanup") ?? "null") as { state: unknown } | null;
    expect(saved?.state).toEqual({ lastCleanedAt: 1_766_000_000_000 });
  });
});
