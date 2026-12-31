// Fixtures of the Apps screen (src/lib/types.ts > Apps da Store / Programas instalados / Inicialização).
// Names, publishers and startup origins come from the backend (already translated by Rust): any text works.
import type {
  AppxApp,
  InstalledProgram,
  Leftover,
  LeftoverReview,
  ProgramsReport,
  StartupItem,
  UninstallFinished,
} from "@/lib/types";

const DAY_SECS = 86_400;

/**
 * Unix seconds of `days` days ago (what the backend sends in `lastUsed` / `installedAt`), a minute into that day
 * so `daysSince` gives exactly `days` while the test runs.
 */
export function daysAgo(days: number, now = Date.now()): number {
  return Math.floor(now / 1000) - days * DAY_SECS - 60;
}

export function installedProgram(overrides: Partial<InstalledProgram> = {}): InstalledProgram {
  return {
    id: "HKLM\\Uninstall\\7-Zip",
    name: "7-Zip",
    publisher: "Igor Pavlov",
    version: "24.08",
    sizeBytes: 5 * 1024 ** 2,
    installedAt: daysAgo(400),
    lastUsed: daysAgo(3),
    kind: "app",
    protected: false,
    canUninstall: true,
    completeBlocked: null,
    ...overrides,
  };
}

export function programsReport(overrides: Partial<ProgramsReport> = {}): ProgramsReport {
  return { programs: [installedProgram()], prefetchRead: true, trackingEnabled: true, ...overrides };
}

export function appxApp(overrides: Partial<AppxApp> = {}): AppxApp {
  return {
    id: "Microsoft.BingNews_8wekyb3d8bbwe",
    name: "News",
    publisher: "Microsoft Corporation",
    recommendedRemove: true,
    lastUsed: null,
    ...overrides,
  };
}

export function startupItem(overrides: Partial<StartupItem> = {}): StartupItem {
  return {
    id: "hkcu-run:Discord",
    name: "Discord",
    command: '"C:\\Users\\Test\\AppData\\Local\\Discord\\Update.exe" --processStart Discord.exe',
    location: "HKCU Run",
    enabled: true,
    protected: false,
    managedByPolicy: false,
    ...overrides,
  };
}

/** Payload of `programs://uninstall-finished` (UNINSTALL_FINISHED_EVENT). */
export function uninstallFinished(overrides: Partial<UninstallFinished> = {}): UninstallFinished {
  return {
    id: "HKLM\\Uninstall\\7-Zip",
    name: "7-Zip",
    removed: true,
    closeStatus: "closed",
    complete: false,
    ...overrides,
  };
}

export function leftover(overrides: Partial<Leftover> = {}): Leftover {
  return {
    id: "0",
    path: "C:\\Users\\Test\\AppData\\Roaming\\7-Zip",
    kind: "folder",
    sizeBytes: 2048,
    selected: true,
    personal: false,
    needsAdmin: false,
    ...overrides,
  };
}

export function leftoverReview(overrides: Partial<LeftoverReview> = {}): LeftoverReview {
  return { id: "1", program: "7-Zip", items: [leftover()], ...overrides };
}
