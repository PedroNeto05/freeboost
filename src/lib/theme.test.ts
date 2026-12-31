import { readFileSync } from "node:fs";
import { waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useSettings } from "@/stores/settings";
import { mockTauri, runOutsideTauri } from "@/test/tauri";
import { startTheme } from "./theme";

const bootTheme = new Function(readFileSync("public/theme-init.js", "utf8"));
const root = document.documentElement;
const settingsKey = "freeboost-settings";
let stop: (() => void) | undefined;

afterEach(() => {
  stop?.();
  stop = undefined;
  root.classList.remove("dark");
  delete root.dataset.theme;
  root.style.removeProperty("--window-background");
});

function expectTheme(theme: string) {
  expect(root.dataset.theme).toBe(theme);
  expect(root.classList.contains("dark")).toBe(theme !== "light");
}

function mockWindowsScheme(light: boolean) {
  const media = Object.assign(new EventTarget(), {
    matches: light,
    media: "(prefers-color-scheme: light)",
    onchange: null,
    addListener() {},
    removeListener() {},
  });
  const matchMedia = vi.spyOn(window, "matchMedia").mockReturnValue(media);
  const remove = vi.spyOn(media, "removeEventListener");
  return {
    matchMedia,
    remove,
    change(matches: boolean) {
      media.matches = matches;
      media.dispatchEvent(Object.assign(new Event("change"), { matches }));
    },
  };
}

it("defaults to Dark even when Windows is light", () => {
  runOutsideTauri();
  const { matchMedia } = mockWindowsScheme(true);
  bootTheme();
  stop = startTheme();
  expect(useSettings.getState().theme).toBe("dark");
  expectTheme("dark");
  expect(matchMedia).not.toHaveBeenCalled();
});

it.each(["light", "dark", "dark-green"] as const)("persists %s and applies it before the app loads", async (theme) => {
  runOutsideTauri();
  useSettings.getState().set({ theme });
  const saved = localStorage.getItem(settingsKey)!;
  expect(JSON.parse(saved).state.theme).toBe(theme);
  useSettings.setState(useSettings.getInitialState(), true);
  localStorage.setItem(settingsKey, saved);

  bootTheme();
  expectTheme(theme);
  await useSettings.persist.rehydrate();
  stop = startTheme();
  expect(useSettings.getState().theme).toBe(theme);
  expectTheme(theme);
});

it.each([
  '{ "state": { "theme": "sepia" }, "version": 0 }',
  '{ "state": { "theme": ["light"] }, "version": 0 }',
  '{ "state": { "language": "en" }, "version": 0 }',
  "malformed JSON",
])("falls back to Dark for saved settings %s", async (saved) => {
  runOutsideTauri();
  localStorage.setItem(settingsKey, saved);
  bootTheme();
  expectTheme("dark");
  await useSettings.persist.rehydrate();
  stop = startTheme();
  expect(useSettings.getState().theme).toBe("dark");
  expectTheme("dark");
});

it("resolves saved System at startup and detaches its listener after a manual choice", async () => {
  runOutsideTauri();
  const windows = mockWindowsScheme(true);
  localStorage.setItem(settingsKey, JSON.stringify({ state: { theme: "system" }, version: 0 }));
  bootTheme();
  expectTheme("light");
  await useSettings.persist.rehydrate();
  stop = startTheme();
  windows.change(false);
  expectTheme("dark");
  windows.change(true);
  expectTheme("light");
  expect(useSettings.getState().theme).toBe("system");
  useSettings.getState().set({ theme: "dark-green" });
  expect(windows.remove).toHaveBeenCalledWith("change", expect.any(Function));
  windows.change(false);
  expectTheme("dark-green");
});

it("sets the native background at boot and only reveals the window once", async () => {
  const tauri = mockTauri({ sync_window_background: undefined });
  root.style.setProperty("--window-background", "#121212");
  stop = startTheme();
  root.style.setProperty("--window-background", "#f4f4f4");
  useSettings.getState().set({ theme: "light" });
  await waitFor(() =>
    expect(tauri.callsTo("sync_window_background")).toEqual([
      { color: "#121212", reveal: true },
      { color: "#f4f4f4", reveal: false },
    ]),
  );
});
