import type { ReactNode } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { Activity } from "lucide-react";
import { Note } from "@/components/layout/note";
import { Section, SettingsGroup } from "@/components/layout/section";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { errorMessage, formatBytes, formatNumber, formatPercent } from "@/lib/format";
import type { DiagnosticLatency, DiagnosticReport } from "@/lib/types";

const SEVERITY = {
  advisory: "secondary",
  warning: "outline",
  critical: "destructive",
} as const;

const optionalNumber = (value: number | null) => (value == null ? null : formatNumber(value));

/** Values the hardware did not report are left out, never shown as zero. */
function Metrics({ values }: { values: [string, string | null][] }) {
  const reported = values.filter(([, value]) => value !== null);
  return (
    <dl className="grid grid-cols-2 gap-x-3 gap-y-2 sm:grid-cols-3">
      {reported.map(([label, value]) => (
        <div key={label} className="min-w-0">
          <dt className="text-xs text-muted-foreground">{label}</dt>
          <dd className="text-sm tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function ReadingGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="space-y-3">
      <h3 className="text-sm font-medium">{title}</h3>
      {children}
    </div>
  );
}

function Latency({ latency }: { latency: DiagnosticLatency }) {
  const { t } = useTranslation("hardware");
  return (
    <ReadingGroup title={t("diagnostic.latency")}>
      {latency.state !== "measured" ? (
        <p className="text-sm text-muted-foreground">{t(`diagnostic.trace.${latency.state}`)}</p>
      ) : (
        <>
          {latency.incomplete && <Note tone="warning">{t("diagnostic.trace.incomplete")}</Note>}
          {latency.drivers.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t("diagnostic.trace.empty")}</p>
          ) : (
            <SettingsGroup>
              {latency.drivers.map(({ driver, maxUs, totalUs }) => (
                <div key={driver} className="space-y-2 px-3 py-2.5">
                  <h4 className="text-sm font-medium break-all">{driver}</h4>
                  <Metrics
                    values={[
                      [t("diagnostic.max"), formatNumber(Math.round(maxUs))],
                      [t("diagnostic.total"), formatNumber(Math.round(totalUs))],
                    ]}
                  />
                </div>
              ))}
            </SettingsGroup>
          )}
        </>
      )}
    </ReadingGroup>
  );
}

function Readings({ report }: { report: DiagnosticReport }) {
  const { t } = useTranslation("hardware");
  const diskLabel = (number: number) => t("diagnostic.disk", { number: formatNumber(number) });
  const unit = (value: number | null, label: "celsius" | "watts" | "mhz" | "rpm") =>
    value == null ? null : t(`diagnostic.unit.${label}`, { value: formatNumber(Math.round(value)) });

  return (
    <>
      <ReadingGroup title={t("diagnostic.findings")}>
        {report.findings.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("diagnostic.noFindings")}</p>
        ) : (
          <SettingsGroup>
            {report.findings.map(({ kind, severity, subject, diskNumber }, index) => (
              <div key={index} className="space-y-1 px-3 py-2.5">
                <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <Badge
                    variant={SEVERITY[severity]}
                    className={severity === "warning" ? "font-medium text-warning" : undefined}
                  >
                    {t(`diagnostic.severity.${severity}`)}
                  </Badge>
                  <span className="text-sm font-medium break-words">
                    {subject ?? (diskNumber == null ? null : diskLabel(diskNumber))}
                  </span>
                </div>
                <p className="text-sm text-muted-foreground">{t(`diagnostic.advice.${kind}`)}</p>
              </div>
            ))}
          </SettingsGroup>
        )}
      </ReadingGroup>
      <ReadingGroup title={t("diagnostic.gpu")}>
        <p className="text-sm text-muted-foreground">{t("diagnostic.temperatureNote")}</p>
        {report.gpus.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("diagnostic.noGpu")}</p>
        ) : (
          <SettingsGroup>
            {report.gpus.map((gpu, index) => {
              const values: [string, string | null][] = [
                [t("diagnostic.temperature"), unit(gpu.temperatureC, "celsius")],
                [t("diagnostic.hotspot"), unit(gpu.hotspotC, "celsius")],
                [t("diagnostic.power"), unit(gpu.powerW, "watts")],
                [t("diagnostic.usage"), gpu.usagePercent == null ? null : formatPercent(gpu.usagePercent)],
                [t("diagnostic.clock"), unit(gpu.clockMhz, "mhz")],
                gpu.fanPercent == null
                  ? [t("diagnostic.fan"), unit(gpu.fanRpm, "rpm")]
                  : [t("diagnostic.fanTarget"), formatPercent(gpu.fanPercent)],
                [t("diagnostic.memory"), gpu.memoryUsedBytes == null ? null : formatBytes(gpu.memoryUsedBytes)],
              ];
              return (
                <div key={index} className="space-y-2 px-3 py-2.5">
                  <h4 className="text-sm font-medium break-words">{gpu.name}</h4>
                  {values.some(([, value]) => value !== null) ? (
                    <Metrics values={values} />
                  ) : (
                    <p className="text-sm text-muted-foreground">{t("diagnostic.noGpuSensors")}</p>
                  )}
                </div>
              );
            })}
          </SettingsGroup>
        )}
      </ReadingGroup>
      <ReadingGroup title={t("diagnostic.storage")}>
        {report.disks.length > 0 && report.latency?.state === "adminRequired" && (
          <p className="text-sm text-muted-foreground">{t("diagnostic.disksAdmin")}</p>
        )}
        {report.disks.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("diagnostic.noDisks")}</p>
        ) : (
          <SettingsGroup>
            {report.disks.map((disk) => (
              <div key={disk.number} className="space-y-2 px-3 py-2.5">
                <h4 className="text-sm font-medium break-words">{disk.model ?? diskLabel(disk.number)}</h4>
                <Metrics
                  values={[
                    [t("diagnostic.diskType"), disk.kind == null ? null : t(`diagnostic.media.${disk.kind}`)],
                    [t("diagnostic.health"), disk.health == null ? null : t(`diagnostic.diskHealth.${disk.health}`)],
                    [t("diagnostic.temperature"), unit(disk.temperatureC, "celsius")],
                    [t("diagnostic.wear"), disk.wearPercent == null ? null : formatPercent(disk.wearPercent)],
                    [t("diagnostic.readErrors"), optionalNumber(disk.readErrorsTotal)],
                    [t("diagnostic.writeErrors"), optionalNumber(disk.writeErrorsTotal)],
                    [t("diagnostic.readUncorrected"), optionalNumber(disk.readErrorsUncorrected)],
                    [t("diagnostic.writeUncorrected"), optionalNumber(disk.writeErrorsUncorrected)],
                  ]}
                />
              </div>
            ))}
          </SettingsGroup>
        )}
      </ReadingGroup>
      {report.latency && <Latency latency={report.latency} />}
    </>
  );
}

export function Diagnostics() {
  const { t } = useTranslation(["hardware", "common"]);
  const scan = useQuery({
    queryKey: ["hardware-diagnostics"],
    queryFn: api.hardwareDiagnose,
    enabled: false,
    retry: false,
  });
  const cancel = useMutation({ mutationFn: api.hardwareDiagnoseCancel });
  const hideCloseGames = !scan.isFetching && scan.data?.block === "gameOpen";
  return (
    <Section
      title={t("diagnostic.title")}
      description={hideCloseGames ? undefined : t("diagnostic.closeGames")}
      grouped={false}
    >
      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant="outline"
          disabled={scan.isFetching || cancel.isPending}
          onClick={() => {
            cancel.reset();
            void scan.refetch({ cancelRefetch: false });
          }}
        >
          {scan.isFetching ? <Spinner aria-hidden /> : <Activity />}
          {scan.isFetching ? t("diagnostic.running") : t("diagnostic.measure")}
        </Button>
        {scan.isFetching && (
          <Button variant="ghost" disabled={cancel.isPending || cancel.isSuccess} onClick={() => cancel.mutate()}>
            {t("common:actions.cancel")}
          </Button>
        )}
      </div>
      {cancel.isError && <Note tone="warning">{errorMessage(cancel.error)}</Note>}
      {!scan.isFetching &&
        (scan.isError ? (
          <Note tone="warning">{errorMessage(scan.error)}</Note>
        ) : scan.data?.block ? (
          <p role="status" className="text-sm text-muted-foreground">
            {t(`diagnostic.block.${scan.data.block}`)}
          </p>
        ) : (
          scan.data && <Readings report={scan.data} />
        ))}
    </Section>
  );
}
