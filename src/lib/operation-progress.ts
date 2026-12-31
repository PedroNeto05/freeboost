import { Channel, invoke, isTauri, type InvokeArgs } from "@tauri-apps/api/core";
import { beginOperation, type OperationScope } from "@/stores/operation-progress";
import type common from "@/locales/en/common.json";
import type { DeepScanProgress } from "./types";

export type OperationLabel = keyof typeof common.progress.operations;
type StageLabel = keyof typeof common.progress.stages;
export interface ProgressUpdate {
  operation?: string;
  stageIndex: number;
  stageTotal: number;
  stage?: StageLabel | null;
  percent?: number | null;
  itemsDone?: number | null;
  itemsTotal?: number | null;
  filesDone?: number | null;
  deepScanPhase?: DeepScanProgress["phase"];
}

type Report = (progress: ProgressUpdate) => void;

export async function withOperation<T>(
  label: OperationLabel,
  run: (report: Report) => Promise<T>,
  scope?: OperationScope,
): Promise<T> {
  const operation = beginOperation(label, scope);
  try {
    return await run(operation.report);
  } finally {
    operation.finish();
  }
}

export function invokeTracked<T>(command: string, label: OperationLabel, args?: InvokeArgs, scope?: OperationScope) {
  return withOperation(label, () => invoke<T>(command, args), scope);
}

export function invokeReporting<T>(
  command: string,
  label: OperationLabel,
  args?: InvokeArgs,
  report?: Report,
  scope?: OperationScope,
) {
  const run = (onProgress: Report) =>
    isTauri()
      ? invoke<T>(command, { ...args, progress: new Channel<ProgressUpdate>(onProgress) })
      : invoke<T>(command, args);
  return report ? run(report) : withOperation(label, run, scope);
}
