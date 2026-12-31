import { useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import { PageShell } from "@/components/layout/page-shell";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { Stat, StatGrid, UsageBar } from "@/components/layout/stat";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { hasWarning } from "@/lib/tweak-meta";
import { errorMessage, formatBytes, formatNumber, formatPercent, formatUptime } from "@/lib/format";
import { queries, USAGE_REFRESH_MS } from "@/lib/queries";
import { BACKUPS_TARGET_ID, type DiskInfo, type TweakInfo } from "@/lib/types";
import { cn } from "@/lib/utils";
import { isTargetSelected, useCleanupStore } from "@/stores/cleanup";
import { useNavigation } from "@/stores/navigation";

const DASH = "—";
const INFO_ROW = "min-h-12 py-2.5";
const QUICK_PREVIEW_LIMIT = 3;
/** Espaço não separável: um espaço comum colapsa (altura 0) e a faixa de números pularia quando o dado chega. */
const NO_HINT = "\u00a0";
/** A primeira leitura de CPU volta null (sem intervalo para medir): a próxima vem logo depois. */
const FIRST_CPU_RETRY_MS = 300;

/**
 * Tweaks recomendados, seguros e ainda não aplicados. Os que podem afetar programas instalados
 * (conflito "enable" com severidade "warning") ficam de fora e são contados em `skipped`.
 */
function quickCandidates(tweaks: TweakInfo[] | undefined) {
  const candidates: TweakInfo[] = [];
  let skipped = 0;
  for (const t of tweaks ?? []) {
    if (t.kind !== "toggle" || !t.recommended || t.risk !== "safe" || t.applied === true || t.locked) continue;
    if (hasWarning(t)) skipped++;
    else candidates.push(t);
  }
  return { candidates, skipped };
}

/** Bloco principal: estado das otimizações + botão "Otimizar agora". */
function QuickOptimize() {
  const { t } = useTranslation(["dashboard", "common"]);
  const queryClient = useQueryClient();
  const setPage = useNavigation((s) => s.setPage);
  const { data: tweaks, error: tweaksError } = useQuery(queries.tweaks);
  const [confirmOpen, setConfirmOpen] = useState(false);
  // Sem dados e com erro: diz que falhou (senão ficaria "Verificando…" para sempre).
  const loadFailed = !tweaks && tweaksError != null;

  const { candidates, skipped } = useMemo(() => quickCandidates(tweaks), [tweaks]);
  const toggles = tweaks?.filter((tw) => tw.kind === "toggle") ?? [];
  const activeCount = toggles.filter((tw) => tw.applied === true).length;
  const activePercent = toggles.length > 0 ? (activeCount / toggles.length) * 100 : 0;

  // Uma chamada só (`apply_tweaks`): o backend aplica tudo, nunca para no primeiro erro e diz se precisa reiniciar.
  const quick = useMutation({
    mutationFn: (list: TweakInfo[]) =>
      api.applyTweaks(
        list.map((tw) => ({ id: tw.id, enabled: true })),
        [],
      ),
    onSuccess: ({ applied, failed, restartRequired }) => {
      const withRestart = (text: string) => (restartRequired ? `${text} ${t("quick.toast.restart")}` : text);
      if (failed.length === 0) {
        toast.success(withRestart(t("quick.toast.success", { count: applied.length })), {
          persistent: restartRequired,
        });
      } else {
        const appliedText = t("quick.toast.applied", { count: applied.length });
        toast.warning(withRestart(t("quick.toast.partial", { applied: appliedText, failed: failed.length })), {
          id: JSON.stringify([
            "quick-optimization",
            restartRequired,
            applied.length,
            failed.length,
            failed.slice(0, 3),
          ]),
          description: (
            <ul className="flex flex-col gap-0.5">
              {failed.slice(0, 3).map((f) => (
                <li key={f.id}>
                  {f.name}: {f.error}
                </li>
              ))}
              {failed.length > 3 ? <li>{t("quick.toast.more", { count: failed.length - 3 })}</li> : null}
            </ul>
          ),
        });
      }
    },
    onError: (error) => toast.error(t("quick.toast.failed"), { description: errorMessage(error) }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: queries.tweaks.queryKey }),
  });

  const done = tweaks !== undefined && candidates.length === 0;
  const headline = !tweaks
    ? loadFailed
      ? t("quick.loadFailed")
      : t("quick.checking")
    : done
      ? t(skipped > 0 ? "quick.review" : "quick.allDone")
      : t("quick.pending", { count: candidates.length });
  const detail = loadFailed
    ? errorMessage(tweaksError)
    : candidates.length === 0 && skipped > 0
      ? t("quick.confirm.skipped", { count: skipped })
      : null;

  return (
    <section className="flex flex-col gap-5 rounded-lg border bg-card p-6">
      <div className="flex flex-wrap items-start justify-between gap-x-8 gap-y-4">
        <div className="min-w-0 flex-1 basis-72">
          <h2 className="text-lg font-semibold">{headline}</h2>
          <p className="mt-1 text-sm text-muted-foreground">
            {detail ? <>{detail} </> : null}
            <span>{t("quick.antiCheatNote")}</span>
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="ghost" size="lg" onClick={() => setPage("optimizations")}>
            {t("quick.viewTweaks")}
          </Button>
          {done && skipped === 0 && !quick.isPending ? null : (
            <Button
              size="lg"
              className="min-w-40 px-4"
              disabled={quick.isPending || candidates.length === 0}
              onClick={() => setConfirmOpen(true)}
            >
              {quick.isPending ? <Spinner /> : null}
              {quick.isPending ? t("quick.applying") : t("quick.optimizeNow")}
            </Button>
          )}
        </div>
      </div>
      {candidates.length > 0 ? (
        <ul className="flex flex-wrap gap-2 text-sm text-muted-foreground">
          {candidates.slice(0, QUICK_PREVIEW_LIMIT).map((tw) => (
            <li key={tw.id} className="rounded-md bg-muted px-2 py-1 wrap-anywhere">
              {tw.name}
            </li>
          ))}
          {candidates.length > QUICK_PREVIEW_LIMIT ? (
            <li className="self-center tabular-nums">
              {t("quick.previewMore", { remaining: formatNumber(candidates.length - QUICK_PREVIEW_LIMIT) })}
            </li>
          ) : null}
        </ul>
      ) : null}
      <div className="flex flex-col gap-2">
        <div className="flex items-baseline justify-between gap-4 text-sm">
          <span className="text-muted-foreground">{t("quick.active")}</span>
          <span className="text-muted-foreground tabular-nums">
            <Trans
              t={t}
              i18nKey="quick.activeCount"
              values={{ active: tweaks ? activeCount : DASH, total: tweaks ? toggles.length : DASH }}
              components={{ strong: <span className="font-semibold text-foreground" /> }}
            />
          </span>
        </div>
        <Progress value={activePercent} aria-label={t("quick.active")} className="h-1.5" />
      </div>

      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={t("quick.confirm.title", { count: candidates.length })}
        description={t("quick.confirm.description")}
        confirmLabel={t("common:actions.apply")}
        onConfirm={() => quick.mutate(candidates)}
      >
        <ul className="flex max-h-48 flex-col gap-1 overflow-y-auto text-sm">
          {candidates.map((tw) => (
            <li key={tw.id} className="break-words">
              {tw.name}
            </li>
          ))}
        </ul>
        {skipped > 0 ? (
          <p className="text-[13px] text-muted-foreground">{t("quick.confirm.skipped", { count: skipped })}</p>
        ) : null}
      </ConfirmDialog>
    </section>
  );
}

/** Atalhos para outras telas; título em `layout:nav.<id>` e descrição em `dashboard:shortcuts.<id>`. */
const SHORTCUTS = ["profiles", "cleanup", "deepscan"] as const;

function Shortcuts() {
  const { t } = useTranslation(["dashboard", "layout"]);
  const setPage = useNavigation((s) => s.setPage);
  const { data: report } = useQuery(queries.hardware);
  const { data: cleanupTargets } = useQuery({ ...queries.cleanupTargets, enabled: false });
  const cleanupSelection = useCleanupStore((s) => s.selection);
  // Os backups vão para a Lixeira depois que ela é esvaziada.
  const reclaimable = cleanupTargets?.reduce(
    (sum, target) =>
      target.id !== BACKUPS_TARGET_ID && isTargetSelected(cleanupSelection, target) ? sum + target.sizeBytes : sum,
    0,
  );
  const improve = report?.checks.filter((c) => c.status === "improve").length;
  return (
    <Section title={t("shortcuts.title")}>
      {SHORTCUTS.map((id) => (
        <SettingsRow
          key={id}
          title={t(`layout:nav.${id}`)}
          description={t(`shortcuts.${id}`)}
          meta={
            id === "cleanup" && reclaimable !== undefined
              ? t("shortcuts.reclaimable", { size: formatBytes(reclaimable) })
              : undefined
          }
          onClick={() => setPage(id)}
        />
      ))}
      <SettingsRow
        title={t("layout:nav.hardware")}
        description={t("shortcuts.hardware")}
        meta={
          improve == null ? null : improve > 0 ? (
            <span className="font-medium text-warning">{t("shortcuts.improvements", { count: improve })}</span>
          ) : (
            t("shortcuts.allGood")
          )
        }
        onClick={() => setPage("hardware")}
      />
    </Section>
  );
}

function DiskRow({ disk }: { disk: DiskInfo }) {
  const { t } = useTranslation("dashboard");
  const used = disk.totalBytes - disk.availableBytes;
  const percent = disk.totalBytes > 0 ? (used / disk.totalBytes) * 100 : 0;
  const kind = disk.kind === "unknown" ? null : t(`storage.kind.${disk.kind}`);
  return (
    <SettingsRow
      className={INFO_ROW}
      title={[disk.mount.replace(/\\$/, ""), kind].filter(Boolean).join(" ") + (disk.name ? ` · ${disk.name}` : "")}
      description={t("storage.free", {
        free: formatBytes(disk.availableBytes),
        total: formatBytes(disk.totalBytes),
      })}
      control={
        <div className="flex w-44 items-center gap-3">
          <UsageBar value={percent} className="flex-1" />
          <span
            className={cn(
              "w-9 text-right text-sm tabular-nums",
              percent >= 90 ? "font-medium text-destructive" : "text-muted-foreground",
            )}
          >
            {formatPercent(percent)}
          </span>
        </div>
      }
    />
  );
}

export default function DashboardPage() {
  const { t } = useTranslation("dashboard");
  // Polling de uso só enquanto o Painel está visível (a página fica montada quando escondida).
  const visible = useNavigation((s) => s.page === "dashboard");
  const { data: info } = useQuery(queries.systemInfo);
  const { data: dualboot, isPending: dualbootPending } = useQuery(queries.dualboot);
  const { data: usage, refetch: refetchUsage } = useQuery({
    ...queries.systemUsage,
    refetchInterval: (query) =>
      !visible ? false : query.state.data?.cpuPercent == null ? FIRST_CPU_RETRY_MS : USAGE_REFRESH_MS,
  });
  // Ao voltar para o Painel, o valor guardado é de quando ele saiu da tela: lê de novo na hora.
  const wasVisible = useRef(visible);
  useEffect(() => {
    if (visible && !wasVisible.current) void refetchUsage();
    wasVisible.current = visible;
  }, [visible, refetchUsage]);

  const memPercent =
    usage && usage.memoryTotalBytes > 0 ? (usage.memoryUsedBytes / usage.memoryTotalBytes) * 100 : undefined;

  return (
    <PageShell title={t("page.title")}>
      <QuickOptimize />

      <Section title={t("usage.title")} grouped={false}>
        <StatGrid>
          <Stat
            label={t("usage.cpu")}
            value={formatPercent(usage?.cpuPercent)}
            hint={info ? t("usage.cpuHint", { cores: info.cpuCores, threads: info.cpuThreads }) : NO_HINT}
          >
            <UsageBar value={usage?.cpuPercent ?? undefined} />
          </Stat>
          <Stat
            label={t("usage.memory")}
            value={formatPercent(memPercent)}
            hint={
              usage
                ? t("usage.memoryHint", {
                    used: formatBytes(usage.memoryUsedBytes),
                    total: formatBytes(usage.memoryTotalBytes),
                  })
                : NO_HINT
            }
          >
            <UsageBar value={memPercent} />
          </Stat>
          <Stat
            label={t("usage.uptime")}
            value={formatUptime(usage?.uptimeSecs)}
            hint={usage ? t("usage.processes", { count: usage.processCount }) : NO_HINT}
          />
        </StatGrid>
      </Section>

      <Shortcuts />

      <Section title={t("pc.title")}>
        <SettingsRow className={INFO_ROW} title={t("pc.os")} meta={info ? `${info.osName} ${info.osVersion}` : DASH} />
        <SettingsRow className={INFO_ROW} title={t("pc.cpu")} meta={info?.cpuName ?? DASH} />
        <SettingsRow
          className={INFO_ROW}
          title={t("pc.gpu", { count: Math.max(1, info?.gpuNames.length ?? 1) })}
          meta={info?.gpuNames.length ? info.gpuNames.join(" · ") : DASH}
        />
        <SettingsRow className={INFO_ROW} title={t("pc.ram")} meta={info ? formatBytes(info.totalMemoryBytes) : DASH} />
        <SettingsRow className={INFO_ROW} title={t("pc.hostname")} meta={info?.hostname ?? DASH} />
        {/* A linha já ocupa o lugar dela enquanto a detecção não chega, para a tela não pular. */}
        {dualboot?.scanned || dualbootPending ? (
          <SettingsRow
            className={INFO_ROW}
            title={t("pc.dualboot")}
            meta={!dualboot ? DASH : dualboot.detected ? dualboot.systems.map((s) => s.name).join(" · ") : t("pc.none")}
          />
        ) : null}
      </Section>

      <Section title={t("storage.title")}>
        {info?.disks.length ? (
          info.disks.map((disk) => <DiskRow key={disk.mount} disk={disk} />)
        ) : (
          // Enquanto as informações não chegam (abertura do app), um traço como no resto da tela, não "nenhum disco".
          <SettingsRow className={INFO_ROW} title={info ? t("storage.empty") : DASH} />
        )}
      </Section>
    </PageShell>
  );
}
