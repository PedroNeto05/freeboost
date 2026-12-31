import { CircleCheck } from "lucide-react";
import { Trans, useTranslation } from "react-i18next";

import { formatBytes, formatNumber, formatPercent } from "@/lib/format";
import { OperationElapsed, OperationTrack } from "@/components/layout/operation-progress";
import { showsFreed } from "@/lib/report";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { Stat, StatGrid } from "@/components/layout/stat";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { useDeepScanStore } from "@/stores/deepscan";
import { useNavigation } from "@/stores/navigation";
import { phaseLabel } from "./labels";
import { StatusMessage } from "@/components/layout/status-message";

/** Itens de "O que é verificado"; título e descrição em `deepscan:idle.checked.<chave>`. */
const CHECKED_KEYS = ["unused", "orphanFolders", "registry"] as const;

export function DeepScanIdlePanel() {
  const { t } = useTranslation("deepscan");
  const start = useDeepScanStore((s) => s.start);
  return (
    <>
      <section className="flex flex-wrap items-center justify-between gap-x-8 gap-y-4 rounded-lg border bg-card p-6">
        <div className="min-w-0 flex-1 basis-72">
          <h2 className="text-lg font-semibold">{t("idle.title")}</h2>
          <p className="mt-1 text-sm text-muted-foreground">{t("idle.description")}</p>
        </div>
        <Button size="lg" onClick={() => void start()}>
          {t("idle.start")}
        </Button>
      </section>
      <Section title={t("idle.checked.title")}>
        {CHECKED_KEYS.map((key) => (
          <SettingsRow
            key={key}
            title={t(`idle.checked.${key}.title`)}
            description={t(`idle.checked.${key}.description`)}
          />
        ))}
      </Section>
    </>
  );
}

export function DeepScanScanningPanel() {
  const { t } = useTranslation(["deepscan", "common"]);
  const progress = useDeepScanStore((s) => s.progress);
  const cancelling = useDeepScanStore((s) => s.cancelling);
  const cancel = useDeepScanStore((s) => s.cancel);
  const percent = progress ? Math.min(100, Math.max(0, progress.percent)) : null;
  const startedAt = useDeepScanStore((s) => s.scanStartedAt);
  const visible = useNavigation((s) => s.page === "deepscan");
  const total = progress?.groupsTotal ?? 0;
  const done = progress?.groupsDone;
  const phase = phaseLabel(progress?.phase);

  return (
    <>
      <section className="flex flex-col gap-4 rounded-lg border bg-card p-6">
        <div className="flex items-end justify-between gap-4">
          <div className="min-w-0">
            <h2 className="flex items-center gap-2 text-lg font-semibold">
              <Spinner aria-label={t("scanning.label")} className="size-4 shrink-0 text-muted-foreground" />
              {total > 1 && done != null && done < total
                ? t("common:progress.stage", { index: formatNumber(done + 1), total: formatNumber(total), name: phase })
                : phase}
            </h2>
            <p className="mt-1 truncate font-mono text-xs text-muted-foreground" title={progress?.currentPath}>
              {progress?.currentPath || " "}
            </p>
          </div>
          {percent == null ? null : (
            <span className="shrink-0 text-3xl font-semibold text-primary tabular-nums">{formatPercent(percent)}</span>
          )}
        </div>
        <OperationTrack name={t("scanning.progress")} percent={percent} />
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
          <div className="flex flex-wrap items-center gap-2 text-muted-foreground">
            {done != null && total > 0 ? (
              <span>{t("common:progress.items", { done: formatNumber(done), total: formatNumber(total) })}</span>
            ) : null}
            {visible && startedAt != null ? <OperationElapsed startedAt={startedAt} /> : null}
          </div>
          <Button variant="outline" onClick={cancel} disabled={cancelling}>
            {cancelling ? <Spinner aria-label={t("scanning.cancellingLabel")} /> : null}
            {cancelling ? t("scanning.cancelling") : t("common:actions.cancel")}
          </Button>
        </div>
      </section>
      <StatGrid>
        <Stat label={t("scanning.filesScanned")} value={formatNumber(progress?.filesScanned ?? 0)} />
        <Stat label={t("scanning.foundSoFar")} value={formatBytes(progress?.bytesFound ?? 0)} />
      </StatGrid>
    </>
  );
}

const MAX_ERRORS = 5;

export function DeepScanDonePanel() {
  const { t } = useTranslation("deepscan");
  const report = useDeepScanStore((s) => s.report);
  const start = useDeepScanStore((s) => s.start);

  return (
    <section className="flex flex-col items-center gap-4 rounded-lg border bg-card px-6 py-10 text-center">
      <CircleCheck className="size-8 text-success" />
      <div className="space-y-1">
        <h2 className="text-lg font-semibold">{t("done.title")}</h2>
        {report ? (
          <p className="text-sm text-muted-foreground">
            {showsFreed(report) && (
              <Trans
                t={t}
                i18nKey="done.freed"
                values={{ size: formatBytes(report.freedBytes) }}
                components={{ strong: <span className="font-semibold text-foreground" /> }}
              />
            )}
            {report.recycledBytes ? (
              <>
                {showsFreed(report) && " · "}
                <Trans
                  t={t}
                  i18nKey="done.recycled"
                  values={{ size: formatBytes(report.recycledBytes) }}
                  components={{ strong: <span className="font-semibold text-foreground" /> }}
                />
              </>
            ) : null}
            {" · "}
            {t("done.removed", { count: report.deletedFiles })}
            {report.skippedFiles > 0 ? ` · ${t("done.skipped", { count: report.skippedFiles })}` : ""}
          </p>
        ) : null}
        {report && report.skippedFiles > 0 ? (
          <p className="text-xs text-muted-foreground">{t("done.skippedNote")}</p>
        ) : null}
      </div>
      {report && report.errors.length > 0 ? (
        <ul className="w-full max-w-xl space-y-1 rounded-md border bg-background/40 px-4 py-3 text-left">
          {report.errors.slice(0, MAX_ERRORS).map((error, i) => (
            // Mensagens podem se repetir e a lista não muda depois de pronta: o índice serve de chave.
            <li key={i}>
              <StatusMessage tone="warning">{error}</StatusMessage>
            </li>
          ))}
          {report.errors.length > MAX_ERRORS ? (
            <li className="text-sm text-muted-foreground">
              {t("done.moreWarnings", { count: report.errors.length - MAX_ERRORS })}
            </li>
          ) : null}
        </ul>
      ) : null}
      <Button variant="outline" onClick={() => void start()}>
        {t("newScan")}
      </Button>
    </section>
  );
}
