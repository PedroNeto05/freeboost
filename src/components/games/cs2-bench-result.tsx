import { useTranslation } from "react-i18next";
import { CollapsibleHeader } from "@/components/layout/collapsible-header";
import { Collapsible, CollapsibleContent } from "@/components/ui/collapsible";
import { formatDelta, formatFps } from "@/lib/cs2bench";
import { formatUnixDateTime } from "@/lib/format";
import type { Cs2BenchResult, VProfResult } from "@/lib/types";
import { cn } from "@/lib/utils";
import { StatusMessage } from "@/components/layout/status-message";

/** Uma métrica antes × depois com duas barras proporcionais (divs simples, sem lib de gráfico). */
function Metric({ label, before, after, delta }: { label: string; before: number; after: number; delta: number }) {
  const { t } = useTranslation("cs2bench");
  const max = Math.max(before, after, 1);
  const tone =
    delta > 0.5
      ? "font-semibold text-success"
      : delta < -0.5
        ? "font-semibold text-destructive"
        : "text-muted-foreground";
  const rows = [
    { id: "before", name: t("result.before"), value: before, bar: "bg-control-border" },
    { id: "after", name: t("result.after"), value: after, bar: "bg-primary" },
  ];
  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-baseline justify-between gap-3">
        <span className="text-sm font-medium">{label}</span>
        <span className={cn("text-sm font-semibold tabular-nums", tone)}>{formatDelta(delta)}</span>
      </div>
      {rows.map((r) => (
        <div key={r.id} className="grid grid-cols-[3.5rem_minmax(0,1fr)_4.5rem] items-center gap-3 text-xs">
          <span className="text-muted-foreground">{r.name}</span>
          <div className="h-2 overflow-hidden rounded-full bg-muted">
            <div className={cn("h-full rounded-full", r.bar)} style={{ width: `${(r.value / max) * 100}%` }} />
          </div>
          <span className="text-right font-medium tabular-nums">{t("result.fps", { value: formatFps(r.value) })}</span>
        </div>
      ))}
    </div>
  );
}

/** "250/120 · 260/125" (FPS médio/1% low de cada rodada). */
function roundsText(rounds: VProfResult[]): string {
  return rounds.map((r) => `${formatFps(r.avgFps)}/${formatFps(r.p1Fps)}`).join(" · ");
}

/** Comparativo de um benchmark concluído. */
export function Cs2BenchResultCard({ result }: { result: Cs2BenchResult }) {
  const { t } = useTranslation("cs2bench");
  const { before, after, windows } = result;
  const windowsItems = [
    t("result.tweaks", { count: windows.applied }),
    ...(windows.actionsRun > 0 ? [t("result.tools", { count: windows.actionsRun })] : []),
  ].join(", ");
  return (
    <div className="flex flex-col gap-5 px-4 py-4">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-sm font-medium">{t("result.profile", { profile: result.profileName })}</span>
        <span className="ml-auto text-xs text-muted-foreground">{formatUnixDateTime(result.finishedAt)}</span>
      </div>

      <div className="grid gap-6 sm:grid-cols-2">
        <Metric label={t("result.avgFps")} before={before.avgFps} after={after.avgFps} delta={result.avgDeltaPct} />
        <Metric label={t("result.p1")} before={before.p1Fps} after={after.p1Fps} delta={result.p1DeltaPct} />
      </div>

      {result.mapChanged ? <StatusMessage tone="warning">{t("result.mapChanged")}</StatusMessage> : null}
      {windows.failed.length > 0 ? (
        <div className="flex flex-col gap-1 text-xs">
          <StatusMessage tone="warning">{t("result.windowsFailed")}</StatusMessage>
          {windows.failed.map((f) => (
            <span key={f} className="text-muted-foreground">
              {f}
            </span>
          ))}
        </div>
      ) : null}

      <Collapsible className="group/details">
        <CollapsibleHeader className="-mx-2 w-[calc(100%+1rem)] px-2">{t("result.details")}</CollapsibleHeader>
        <CollapsibleContent>
          <div className="flex flex-col gap-3 pt-2 text-sm leading-relaxed text-muted-foreground">
            <p>{t("result.rounds", { before: roundsText(before.rounds), after: roundsText(after.rounds) })}</p>
            <p>
              {t("result.windowsLine", {
                items: result.restarted ? `${windowsItems} · ${t("result.withRestart")}` : windowsItems,
              })}
            </p>
            {result.videoChanges.length > 0 ? (
              <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-6 gap-y-1">
                {result.videoChanges.map((c) => (
                  <div key={c.key || c.label} className="contents">
                    <dt>{c.label}</dt>
                    <dd className="text-right text-foreground">
                      {c.from ?? "—"} → {c.to}
                    </dd>
                  </div>
                ))}
              </dl>
            ) : (
              <p>{t("result.videoUnchanged")}</p>
            )}
          </div>
        </CollapsibleContent>
      </Collapsible>
    </div>
  );
}
