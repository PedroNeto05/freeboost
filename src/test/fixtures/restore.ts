// Fixtures of Restore (src/lib/types.ts > Restauração): restore points and backups.
import type { BackupFile, GameBackupFile, RestorePoint, RestorePointResult } from "@/lib/types";

/** Unix seconds of 2026-12-20 12:00 UTC (backups carry Unix seconds; the screen formats them). */
export const BACKUP_TIME = 1_797_768_000;

/** A Windows restore point. `createdAt` comes already formatted in the current language by Rust. */
export function restorePoint(overrides: Partial<RestorePoint> = {}): RestorePoint {
  return { sequence: 1, description: "Manual point", createdAt: "12/20/2026 12:00 PM", ...overrides };
}

/** Answer of `restore_create_point`: created (default), failed (`ok: false`) or System Protection off. */
export function restorePointResult(overrides: Partial<RestorePointResult> = {}): RestorePointResult {
  return { ok: true, message: "Restore point created.", protectionOff: false, ...overrides };
}

/** The answer when System Protection is off on drive C: (FreeBoost never turns it on by itself). */
export function protectionOffResult(message = "System Protection is off on drive C:."): RestorePointResult {
  return restorePointResult({ ok: false, protectionOff: true, message });
}

/** A Deep Scan registry backup (.reg). */
export function backupFile(overrides: Partial<BackupFile> = {}): BackupFile {
  return { name: "deepscan-20261220-120000.reg", sizeBytes: 2048, createdAt: BACKUP_TIME, ...overrides };
}

/** A copy of a CS2 file made by the benchmark (only listed, never restored from the Restore screen). */
export function gameBackupFile(overrides: Partial<GameBackupFile> = {}): GameBackupFile {
  return {
    name: "cs2_video-20261220-120000.txt",
    kind: "cs2Video",
    sizeBytes: 4096,
    createdAt: BACKUP_TIME,
    usedByRevert: false,
    ...overrides,
  };
}
