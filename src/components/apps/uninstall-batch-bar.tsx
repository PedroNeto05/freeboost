import { X } from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { OperationTrack } from "@/components/layout/operation-progress";
import { CONTENT_COLUMN } from "@/components/layout/page-shell";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { formatBytes, formatNumber } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useLeftoversStore } from "@/stores/leftovers";
import { type BatchRun, type BatchSummary, canStartBatch, useUninstallBatch } from "@/stores/uninstall-batch";

function Bar({ track, children }: { track?: ReactNode; children: ReactNode }) {
  return (
    <div className="shrink-0 border-t bg-background">
      {track}
      <div className={cn(CONTENT_COLUMN, "flex min-h-12 items-center justify-between gap-4 py-2 text-sm")}>
        {children}
      </div>
    </div>
  );
}

function Running({ run }: { run: BatchRun }) {
  const { t } = useTranslation(["apps", "common"]);
  const resume = useUninstallBatch((s) => s.resume);
  const stop = useUninstallBatch((s) => s.stop);
  const { name, automatic } = run.items[run.index];
  const paused = run.phase === "paused";
  const last = !run.items.some((item, i) => i > run.index && !run.outcomes.has(item.id));
  const position = { position: formatNumber(run.index + 1), total: formatNumber(run.items.length), name };

  const single = run.items.length === 1;
  const track = paused ? null : (
    <OperationTrack
      name={t(`common:progress.operations.${single ? "programUninstall" : "batchUninstall"}`)}
      percent={single ? null : (run.outcomes.size / run.items.length) * 100}
    />
  );

  return (
    <Bar track={track}>
      <p role="status" className="flex min-w-0 items-center gap-2 break-words">
        {paused ? null : <Spinner aria-hidden="true" />}
        <span className="min-w-0">
          {run.manual && !paused
            ? t("programs.automatic.continueInUninstaller", { name })
            : t(
                paused
                  ? "programs.batch.paused"
                  : automatic
                    ? "programs.automatic.progress"
                    : "programs.batch.progress",
                position,
              )}
        </span>
      </p>
      <div className="flex shrink-0 items-center gap-2">
        {paused ? (
          <Button onClick={resume}>{t(last ? "programs.batch.finish" : "programs.batch.resume")}</Button>
        ) : null}
        {paused && last ? null : (
          <Button variant="outline" onClick={stop}>
            {t("programs.batch.stop")}
          </Button>
        )}
      </div>
    </Bar>
  );
}

function Summary({ summary }: { summary: BatchSummary }) {
  const { t } = useTranslation(["apps", "common"]);
  const dismiss = useUninstallBatch((s) => s.dismissSummary);
  const review = useUninstallBatch((s) => s.reviewKept);
  const leftoversIdle = useLeftoversStore((s) => s.phase === "idle");
  const canReview = useUninstallBatch((s) => canStartBatch(s, leftoversIdle));
  const automatic = summary.items.some((item) => item.automatic);
  const outcomes = summary.items.flatMap((item) => {
    const outcome = summary.outcomes.get(item.id);
    return outcome ? [{ ...item, outcome }] : [];
  });
  const removed = outcomes.filter(
    ({ outcome }) => outcome.kind === "removed" || ("removed" in outcome && outcome.removed),
  );
  const displayed = automatic ? outcomes : outcomes.filter(({ outcome }) => outcome.kind !== "removed");
  const recycled = removed.reduce((sum, { outcome }) => {
    const cleanup = outcome.kind === "removed" ? outcome.automatic?.cleanup : null;
    return sum + (cleanup?.status === "finished" ? cleanup.result.recycledBytes : 0);
  }, 0);

  return (
    <Bar>
      <div role={automatic ? undefined : "status"} className="min-w-0 flex-1 break-words">
        <p role={automatic ? "status" : undefined} className="font-medium">
          {t("programs.batch.done", {
            count: summary.items.length,
            removed: formatNumber(removed.length),
            total: formatNumber(summary.items.length),
          })}
          {automatic && recycled > 0 ? ` ${t("leftovers.done.recycled", { size: formatBytes(recycled) })}` : null}
        </p>
        {displayed.length > 0 ? (
          <ul
            aria-label={t(automatic ? "programs.automatic.results" : "programs.batch.keptLabel")}
            className="max-h-40 space-y-1 overflow-y-auto text-muted-foreground"
          >
            {displayed.map(({ id, name, outcome }) => {
              if (!automatic) {
                return (
                  <li key={id}>
                    {name}: {t(`programs.batch.reason.${outcome.kind}`)}
                    {"message" in outcome && outcome.message ? ` (${outcome.message})` : null}
                  </li>
                );
              }
              const details = "automatic" in outcome ? outcome.automatic : undefined;
              const cleanup = details?.cleanup;
              const kept = cleanup?.status === "finished" ? cleanup.result.kept : [];
              return (
                <li key={id}>
                  <span className="font-medium text-foreground">{name}</span> ·{" "}
                  {t(`programs.batch.reason.${outcome.kind}`)}
                  {"message" in outcome && outcome.message ? ` (${outcome.message})` : null}
                  {details?.restartRequired ? ` · ${t("programs.automatic.restart")}` : null}
                  {cleanup && cleanup.status !== "finished"
                    ? ` · ${t(`programs.automatic.cleanup.${cleanup.status}`)}`
                    : null}
                  {kept.length > 0 ? (
                    <div className="my-1 grid justify-items-start gap-1">
                      <p className="text-xs font-medium">{t("programs.automatic.kept")}</p>
                      <ul aria-label={t("programs.automatic.kept")} className="min-w-0 text-xs">
                        {kept.map(({ path, reason }) => (
                          <li key={path} className="break-all">
                            {path} · {t(`leftovers.reason.${reason}`)}
                          </li>
                        ))}
                      </ul>
                      {outcome.kind === "removed" &&
                      !outcome.reviewed &&
                      cleanup?.status === "finished" &&
                      cleanup.reviewAvailable ? (
                        <Button size="sm" variant="outline" disabled={!canReview} onClick={() => review(id)}>
                          {t("programs.automatic.review", { name })}
                        </Button>
                      ) : null}
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ul>
        ) : null}
      </div>
      <Button variant="ghost" size="icon" aria-label={t("common:actions.close")} onClick={dismiss}>
        <X />
      </Button>
    </Bar>
  );
}

/** Andamento e resumo do lote. Montada no App: aparece em qualquer tela. */
export function UninstallBatchBar() {
  const run = useUninstallBatch((s) => s.run);
  const summary = useUninstallBatch((s) => s.summary);
  if (run) return <Running run={run} />;
  return summary ? <Summary summary={summary} /> : null;
}
