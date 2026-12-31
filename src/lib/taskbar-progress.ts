import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow, ProgressBarStatus, type ProgressBarState } from "@tauri-apps/api/window";
import { operationPercent, useOperationProgress } from "@/stores/operation-progress";

type TaskbarValue = number | null | "none";

export function startTaskbarProgress() {
  if (!isTauri()) return () => {};

  const window = getCurrentWindow();
  let desired: TaskbarValue = "none";
  let sent: TaskbarValue | undefined;
  let writing = false;

  // Keep IPC writes ordered and skip intermediate updates while a write is in flight.
  const flush = async () => {
    if (writing) return;
    writing = true;
    while (sent !== desired) {
      sent = desired;
      const state: ProgressBarState =
        sent === "none"
          ? { status: ProgressBarStatus.None }
          : sent === null
            ? { status: ProgressBarStatus.Indeterminate }
            : { status: ProgressBarStatus.Normal, progress: sent };
      try {
        await window.setProgressBar(state);
      } catch {
        // An unavailable taskbar must not interfere with the operation.
      }
    }
    writing = false;
  };

  const sync = ({ active }: ReturnType<typeof useOperationProgress.getState>) => {
    // Map insertion order makes the oldest visible operation stable until it finishes.
    desired = "none";
    for (const operation of active.values()) {
      if (!operation.visible) continue;
      const percent = operationPercent(operation.update);
      desired = percent === null ? null : Math.floor(percent);
      break;
    }
    void flush();
  };

  void flush();
  const unsubscribe = useOperationProgress.subscribe(sync);
  sync(useOperationProgress.getState());
  return unsubscribe;
}
