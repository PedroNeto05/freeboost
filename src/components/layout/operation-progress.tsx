import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Progress } from "@/components/ui/progress";
import { formatDuration, formatExact, formatNumber } from "@/lib/format";
import type { OperationLabel } from "@/lib/operation-progress";
import { phaseLabel } from "@/components/deepscan/labels";
import { operationPercent, type ActiveOperation, useOperationProgress } from "@/stores/operation-progress";

export function OperationElapsed({ startedAt }: { startedAt: number }) {
  const { t } = useTranslation("common");
  const [now, setNow] = useState(() => performance.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(performance.now()), 1_000);
    return () => clearInterval(timer);
  }, []);
  return (
    <span className="shrink-0 text-muted-foreground tabular-nums">
      {t("progress.elapsed", { duration: formatDuration(Math.floor((now - startedAt) / 1_000) * 1_000) })}
    </span>
  );
}

export function OperationTrack({ name, percent }: { name: string; percent: number | null }) {
  return <Progress className="operation-progress-track h-1.5" aria-label={name} value={percent} />;
}

export function OperationBar({
  operation,
  showIndeterminate = false,
}: {
  operation: ActiveOperation;
  showIndeterminate?: boolean;
}) {
  const { t } = useTranslation(["common", "layout", "deepscan"]);
  const { label, startedAt, update } = operation;
  const name = t(`progress.operations.${label}`);
  const stage = update?.deepScanPhase
    ? phaseLabel(update.deepScanPhase)
    : update?.stage
      ? t(`progress.stages.${update.stage}`)
      : null;
  const stageText =
    update && update.stageTotal > 1 && stage
      ? t("progress.stage", {
          index: formatNumber(update.stageIndex),
          total: formatNumber(update.stageTotal),
          name: stage,
        })
      : stage;
  const counts =
    update?.itemsDone != null && update.itemsTotal != null && update.itemsTotal > 1
      ? { done: update.itemsDone, total: update.itemsTotal }
      : null;
  const percent = operationPercent(update);
  return (
    <div className="min-w-0 space-y-1.5 py-1">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 text-xs">
        <span className="min-w-0 wrap-break-word">{name}</span>
        <OperationElapsed startedAt={startedAt} />
      </div>
      <OperationTrack name={name} percent={percent} />
      {showIndeterminate || stageText || counts || percent != null || update?.filesDone != null ? (
        <div className="flex flex-wrap justify-between gap-x-2 text-xs text-muted-foreground">
          {stageText ? <span>{stageText}</span> : null}
          {counts ? (
            <span>{t("progress.items", { done: formatNumber(counts.done), total: formatNumber(counts.total) })}</span>
          ) : null}
          {update?.filesDone != null ? (
            <span>{t("progress.files", { count: update.filesDone, value: formatNumber(update.filesDone) })}</span>
          ) : null}
          {percent != null ? (
            <span className="tabular-nums">
              {t("progress.percent", { value: formatExact(Math.round(percent * 10) / 10) })}
            </span>
          ) : showIndeterminate ? (
            <span>{t("layout:operationProgress.indeterminate")}</span>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/** Dialogs can show their own operation in their focus scope. */
export function OperationProgress({ only }: { only: readonly OperationLabel[] }) {
  const active = useOperationProgress((state) => state.active);
  const operations = [...active.values()].filter((operation) => operation.visible && only.includes(operation.label));
  if (!operations.length) return null;
  return (
    <div className="min-w-0">
      {operations.map((operation) => (
        <OperationBar key={operation.id} operation={operation} />
      ))}
    </div>
  );
}
