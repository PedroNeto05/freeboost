// Fixtures of the system detections (src/lib/types.ts > Sistema / Anti-cheats / Dual boot).
// Each one returns a fresh object; pass overrides for what the test is about.
import type { ActionResult, AntiCheatGate, AntiCheatStatus, DualBootInfo, SystemInfo, SystemUsage } from "@/lib/types";

export const GIB = 1024 ** 3;

export function systemInfo(overrides: Partial<SystemInfo> = {}): SystemInfo {
  return {
    osName: "Windows 11 Pro",
    osVersion: "26100",
    hostname: "TEST-PC",
    cpuName: "AMD Ryzen 7 5800X3D 8-Core Processor",
    cpuCores: 8,
    cpuThreads: 16,
    gpuNames: ["NVIDIA GeForce RTX 3070"],
    totalMemoryBytes: 32 * GIB,
    disks: [{ name: "System", mount: "C:\\", totalBytes: 1000 * GIB, availableBytes: 400 * GIB, kind: "ssd" }],
    isAdmin: true,
    ...overrides,
  };
}

export function systemUsage(overrides: Partial<SystemUsage> = {}): SystemUsage {
  return {
    cpuPercent: 12,
    memoryUsedBytes: 10 * GIB,
    memoryTotalBytes: 32 * GIB,
    uptimeSecs: 3 * 3600 + 25 * 60,
    processCount: 214,
    ...overrides,
  };
}

export function antiCheatStatus(overrides: Partial<AntiCheatStatus> = {}): AntiCheatStatus {
  return { faceit: false, vanguard: false, hvciRunning: false, hvciEnabled: false, ...overrides };
}

export function antiCheatGate(overrides: Partial<AntiCheatGate> = {}): AntiCheatGate {
  return { faceit: false, gamersClub: false, vanguard: false, ...overrides };
}

export function dualBootInfo(overrides: Partial<DualBootInfo> = {}): DualBootInfo {
  return { scanned: true, detected: false, systems: [], utcClock: false, firmwareRead: false, ...overrides };
}

/** Backend messages are already translated by Rust (`t!`): in tests any text works. */
export function actionResult(overrides: Partial<ActionResult> = {}): ActionResult {
  return { ok: true, message: "Done.", ...overrides };
}
