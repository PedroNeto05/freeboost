// Tests of the test helper itself: it must stay in sync with src/lib/api.ts and behave like the backend.
import { listen, type Event } from "@tauri-apps/api/event";
import { describe, expect, it, vi } from "vitest";
import { api } from "@/lib/api";
import apiSource from "@/lib/api.ts?raw";
import { DEEPSCAN_PROGRESS_EVENT, type DeepScanProgress } from "@/lib/types";
import { tweak } from "./fixtures";
import { mockTauri, rejectWith, TAURI_COMMANDS } from "./tauri";

describe("mockTauri", () => {
  it("knows every command src/lib/api.ts invokes (typed responses for all of them)", () => {
    // Every API call must choose a progress policy. Bare Tauri invokes bypass that decision.
    expect(apiSource).not.toMatch(/\binvoke\s*(?:<|\()/);
    const invoked = [
      ...new Set(
        [...apiSource.matchAll(/invoke(?:Quick|Existing|Tracked|Reporting)<[^\n]*?>\(\s*"([^"]+)"/g)].map((m) => m[1]),
      ),
    ];
    expect(invoked.length).toBeGreaterThan(40);
    expect(invoked.filter((cmd) => !(cmd in TAURI_COMMANDS))).toEqual([]);
    // And nothing stale: every mapped command is still called by api.ts.
    expect(Object.keys(TAURI_COMMANDS).filter((cmd) => !invoked.includes(cmd))).toEqual([]);
  });

  it("answers with fixed values or functions of the arguments, and records the calls", async () => {
    const tauri = mockTauri({
      list_tweaks: [tweak()],
      set_tweak: ({ id, enabled }) => tweak({ id, applied: enabled }),
    });

    await expect(api.listTweaks()).resolves.toEqual([tweak()]);
    await expect(api.setTweak("game_mode", true)).resolves.toMatchObject({ id: "game_mode", applied: true });
    expect(tauri.callsTo("set_tweak")).toEqual([{ id: "game_mode", enabled: true }]);
    expect(tauri.calls.map((c) => c.cmd)).toEqual(["list_tweaks", "set_tweak"]);
  });

  it("rejects like the Rust backend (a plain translated string)", async () => {
    mockTauri({ revert_all_tweaks: rejectWith("Acesso negado") });
    await expect(api.revertAllTweaks()).rejects.toBe("Acesso negado");
  });

  it("replaces a response later with on()", async () => {
    const tauri = mockTauri({ is_admin: false });
    await expect(api.isAdmin()).resolves.toBe(false);
    tauri.on("is_admin", true);
    await expect(api.isAdmin()).resolves.toBe(true);
  });

  it("delivers backend events to listen() subscribers", async () => {
    const tauri = mockTauri();
    const handler = vi.fn<(event: Event<DeepScanProgress>) => void>();
    const unlisten = await listen(DEEPSCAN_PROGRESS_EVENT, handler);

    const payload: DeepScanProgress = {
      phase: "temp",
      currentPath: "C:\\Temp",
      filesScanned: 10,
      bytesFound: 1024,
      percent: 5,
    };
    await tauri.emit(DEEPSCAN_PROGRESS_EVENT, payload);
    expect(handler).toHaveBeenCalledWith(expect.objectContaining({ event: DEEPSCAN_PROGRESS_EVENT, payload }));

    await unlisten();
    await tauri.emit(DEEPSCAN_PROGRESS_EVENT, payload);
    expect(handler).toHaveBeenCalledTimes(1);
  });
});
