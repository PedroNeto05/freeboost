// Fixtures of Cleanup (src/lib/types.ts > Limpeza). Names/descriptions come translated from Rust: any text works.
import type { CleanupReport, CleanupTarget } from "@/lib/types";

export const MIB = 1024 ** 2;

export function cleanupTarget(overrides: Partial<CleanupTarget> = {}): CleanupTarget {
  return {
    id: "temp",
    name: "Temporary files",
    description: "Files apps and Windows left in the Temp folders.",
    sizeBytes: 512 * MIB,
    fileCount: 1200,
    dangerous: false,
    defaultSelected: true,
    ...overrides,
  };
}

/** The Prefetch target: cleaning it also resets the "last used" column of Apps > Programs. */
export function prefetchTarget(overrides: Partial<CleanupTarget> = {}): CleanupTarget {
  return cleanupTarget({
    id: "prefetch",
    name: "Prefetch",
    description: "Windows rebuilds it as you open programs.",
    sizeBytes: 40 * MIB,
    fileCount: 300,
    defaultSelected: false,
    ...overrides,
  });
}

/** A target that can't be recovered after cleaning (e.g. the Recycle Bin): asks for confirmation. */
export function dangerousCleanupTarget(overrides: Partial<CleanupTarget> = {}): CleanupTarget {
  return cleanupTarget({
    id: "recycle",
    name: "Recycle Bin",
    description: "Files you deleted.",
    sizeBytes: 2 * 1024 * MIB,
    fileCount: 42,
    dangerous: true,
    defaultSelected: false,
    ...overrides,
  });
}

export function cleanupReport(overrides: Partial<CleanupReport> = {}): CleanupReport {
  return { freedBytes: 512 * MIB, deletedFiles: 1200, skippedFiles: 0, errors: [], ...overrides };
}
