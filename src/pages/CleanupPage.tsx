import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { RefreshCw, Sparkles } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { CleanupTargetRow } from "@/components/cleanup/cleanup-target-row";
import { useMemoryTab } from "@/components/cleanup/use-memory-tab";
import { errorMessage, formatBytes, formatDateTime } from "@/lib/format";
import { EmptyState, ErrorState } from "@/components/layout/query-states";
import { PageShell } from "@/components/layout/page-shell";
import { Section, SettingsGroup } from "@/components/layout/section";
import { SelectionFooter } from "@/components/layout/selection-footer";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { api } from "@/lib/api";
import { invalidate, queries } from "@/lib/queries";
import { sortBySize } from "@/lib/size-order";
import { errorsSummary, reportSummary } from "@/lib/report";
import { BACKUPS_TARGET_ID } from "@/lib/types";
import { cn } from "@/lib/utils";
import { isTargetSelected, useCleanupStore } from "@/stores/cleanup";
import { useNavigation } from "@/stores/navigation";

export default function CleanupPage() {
  const { t } = useTranslation(["cleanup", "common"]);
  const queryClient = useQueryClient();
  const targetsQuery = useQuery(queries.cleanupTargets);
  const targets = targetsQuery.data;

  const selection = useCleanupStore((s) => s.selection);
  const setSelected = useCleanupStore((s) => s.setSelected);
  const lastCleanedAt = useCleanupStore((s) => s.lastCleanedAt);
  const markCleaned = useCleanupStore((s) => s.markCleaned);

  const [confirmOpen, setConfirmOpen] = useState(false);
  const tab = useNavigation((s) => s.tabs.cleanup);
  const setTab = useNavigation((s) => s.setTab);
  // As telas visitadas ficam montadas: a aba RAM só está aberta com a Limpeza à vista.
  const onScreen = useNavigation((s) => s.page === "cleanup");
  const memory = useMemoryTab(onScreen && tab === "memory");

  const selected = useMemo(
    () => (targets ?? []).filter((target) => isTargetSelected(selection, target)),
    [targets, selection],
  );
  const selectedBytes = selected.reduce((sum, target) => sum + target.sizeBytes, 0);
  const selectedDangerous = selected.filter((target) => target.dangerous);
  // Os backups do FreeBoost vão para a Lixeira: a confirmação fala deles à parte.
  const permanent = selectedDangerous.filter((target) => target.id !== BACKUPS_TARGET_ID);
  const backupsSelected = permanent.length < selectedDangerous.length;
  const onlyBackups = backupsSelected && permanent.length === 0;
  // Só a ordem na tela: marcar um item não muda o tamanho, então nada pula de lugar.
  const rows = sortBySize(targets ?? [], (target) => ({ bytes: target.sizeBytes, name: target.name }));

  const run = useMutation({
    mutationFn: (ids: string[]) => api.cleanupRun(ids),
    onSuccess: (report) => {
      markCleaned();
      const summary = reportSummary(report, {
        freed: (size) => t("report.freed", { size }),
        recycled: (size) => t("report.recycled", { size }),
        deleted: (count) => t("report.deleted", { count }),
        skipped: (count) => t("report.skipped", { count }),
      });
      toast.success(summary, { description: errorsSummary(report.errors), persistent: true });
    },
    onError: (error) => toast.error(t("report.failed"), { description: errorMessage(error) }),
    onSettled: (_report, _error, ids) => {
      void queryClient.invalidateQueries({ queryKey: queries.cleanupTargets.queryKey });
      // O Prefetch também alimenta o "último uso" da aba Apps.
      if (ids.includes("prefetch")) void invalidate("programs");
      if (ids.includes(BACKUPS_TARGET_ID)) void invalidate("backups", "gameBackups");
    },
  });

  const runSelected = () => run.mutate(selected.map((target) => target.id));
  const onCleanClick = () => {
    if (selectedDangerous.length > 0) setConfirmOpen(true);
    else runSelected();
  };

  const busy = run.isPending;
  const rescanning = targetsQuery.isRefetching && !busy;
  const hasTargets = targets !== undefined && targets.length > 0;
  const rescan = () => void targetsQuery.refetch();

  let body: ReactNode = null;
  if (targets) {
    body =
      targets.length === 0 ? (
        <SettingsGroup>
          <EmptyState icon={Sparkles} title={t("empty.title")} />
        </SettingsGroup>
      ) : (
        <Section title={t("targets.title")}>
          {rows.map((target) => (
            <CleanupTargetRow
              key={target.id}
              target={target}
              selected={isTargetSelected(selection, target)}
              disabled={busy}
              onToggle={setSelected}
            />
          ))}
        </Section>
      );
  } else if (targetsQuery.isError) {
    body = (
      <SettingsGroup>
        <ErrorState error={targetsQuery.error} onRetry={rescan} />
      </SettingsGroup>
    );
  } else {
    // Varredura do boot ainda não chegou: o cabeçalho da seção já aparece, sem afirmar nada.
    body = (
      <Section title={t("targets.title")} grouped={false}>
        {null}
      </Section>
    );
  }

  return (
    <PageShell
      title={t("title")}
      description={
        tab === "memory"
          ? undefined
          : lastCleanedAt
            ? t("lastCleaned", { date: formatDateTime(lastCleanedAt) })
            : t("neverCleaned")
      }
      actions={
        tab === "memory" ? (
          memory.actions
        ) : (
          <Button variant="outline" onClick={rescan} disabled={busy || targetsQuery.isFetching}>
            <RefreshCw className={cn(rescanning && "animate-spin")} />
            {t("rescan")}
          </Button>
        )
      }
      footer={
        tab === "memory" ? (
          memory.footer
        ) : hasTargets ? (
          <SelectionFooter
            label={t("footer.clean")}
            busy={busy}
            busyText={t("footer.cleaning")}
            spinnerLabel={t("footer.cleaningLabel")}
            disabled={busy || selected.length === 0}
            onClick={onCleanClick}
          >
            <Trans
              t={t}
              i18nKey="footer.selected"
              count={selected.length}
              values={{ size: formatBytes(selectedBytes) }}
              components={{ strong: <span className="font-semibold text-foreground tabular-nums" /> }}
            />
          </SelectionFooter>
        ) : undefined
      }
    >
      <Tabs value={tab} onValueChange={(value) => setTab("cleanup", value as typeof tab)} className="gap-6">
        <TabsList>
          <TabsTrigger value="files" className="px-3">
            {t("tabs.files")}
          </TabsTrigger>
          <TabsTrigger value="memory" className="px-3">
            {t("tabs.memory")}
          </TabsTrigger>
        </TabsList>
        <TabsContent value="files">{body}</TabsContent>
        <TabsContent value="memory">{memory.body}</TabsContent>
      </Tabs>

      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={onlyBackups ? t("confirm.backupsTitle") : t("confirm.title")}
        descriptionClassName="space-y-2"
        description={
          <>
            {onlyBackups ? null : (
              <p>{t("confirm.description", { items: permanent.map((target) => target.name).join(", ") })}</p>
            )}
            {backupsSelected ? <p>{t("confirm.backups")}</p> : null}
          </>
        }
        confirmLabel={onlyBackups ? t("confirm.backupsAction") : t("confirm.action")}
        variant="destructive"
        onConfirm={runSelected}
      />
    </PageShell>
  );
}
