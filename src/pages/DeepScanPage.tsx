import { Sparkles } from "lucide-react";
import { useMemo, useState } from "react";
import { Trans, useTranslation } from "react-i18next";

import { formatBytes, formatDuration, formatNumber } from "@/lib/format";
import { EmptyState } from "@/components/layout/query-states";
import { DeepScanGroupCard } from "@/components/deepscan/deepscan-group-card";
import { groupName } from "@/components/deepscan/labels";
import { DeepScanDonePanel, DeepScanIdlePanel, DeepScanScanningPanel } from "@/components/deepscan/deepscan-panels";
import { PageShell } from "@/components/layout/page-shell";
import { Section, SettingsGroup } from "@/components/layout/section";
import { SelectionFooter } from "@/components/layout/selection-footer";
import { Stat, StatGrid } from "@/components/layout/stat";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { TooltipProvider } from "@/components/ui/tooltip";
import { buildItemIndex, summarizeSelection } from "@/components/deepscan/selection";
import { sortBySize } from "@/lib/size-order";
import { useDeepScanStore } from "@/stores/deepscan";
import { StatusMessage } from "@/components/layout/status-message";

/** Soma da seleção atual (grupos inteiros + itens avulsos); ver `summarizeSelection`. */
function useSelectionSummary() {
  const result = useDeepScanStore((s) => s.result);
  const checkedGroups = useDeepScanStore((s) => s.checkedGroups);
  const checkedItems = useDeepScanStore((s) => s.checkedItems);

  // id do item -> (item, grupo), para somar a seleção avulsa sem percorrer tudo.
  const itemIndex = useMemo(() => buildItemIndex(result?.groups ?? []), [result]);

  return useMemo(
    () => summarizeSelection(result?.groups ?? [], checkedGroups, checkedItems, itemIndex),
    [result, checkedGroups, checkedItems, itemIndex],
  );
}

function DeepScanResults() {
  const result = useDeepScanStore((s) => s.result);
  const phase = useDeepScanStore((s) => s.phase);
  const checkedGroups = useDeepScanStore((s) => s.checkedGroups);
  const checkedItems = useDeepScanStore((s) => s.checkedItems);
  const toggleGroup = useDeepScanStore((s) => s.toggleGroup);
  const toggleItem = useDeepScanStore((s) => s.toggleItem);
  const { t } = useTranslation("deepscan");
  // Só a ordem na tela: marcar um item não muda o tamanho, então nada pula de lugar.
  const groups = sortBySize(result?.groups ?? [], (group) => ({
    bytes: group.totalBytes,
    count: group.itemCount,
    name: groupName(group),
  }));

  if (!result) return null;
  const cleaning = phase === "cleaning";

  if (result.groups.length === 0) {
    return (
      <SettingsGroup>
        <EmptyState
          icon={Sparkles}
          title={t("results.emptyTitle")}
          description={t("results.emptyDescription", { duration: formatDuration(result.durationMs) })}
        />
      </SettingsGroup>
    );
  }

  return (
    <>
      <StatGrid>
        <Stat label={t("results.found")} value={formatBytes(result.totalBytes)} accent />
        <Stat label={t("results.items")} value={formatNumber(result.totalItems)} />
        <Stat label={t("results.duration")} value={formatDuration(result.durationMs)} />
      </StatGrid>

      <Section title={t("results.title")} description={t("results.description")}>
        {groups.map((group) => (
          <DeepScanGroupCard
            key={group.id}
            group={group}
            checked={checkedGroups.has(group.id)}
            checkedItems={checkedItems}
            disabled={cleaning}
            onToggleGroup={toggleGroup}
            onToggleItem={toggleItem}
          />
        ))}
      </Section>
    </>
  );
}

export default function DeepScanPage() {
  const { t } = useTranslation(["deepscan", "common"]);
  const phase = useDeepScanStore((s) => s.phase);
  const start = useDeepScanStore((s) => s.start);
  const clean = useDeepScanStore((s) => s.clean);
  const hasGroups = useDeepScanStore((s) => (s.result?.groups.length ?? 0) > 0);
  const summary = useSelectionSummary();
  const [confirmOpen, setConfirmOpen] = useState(false);

  const showResults = phase === "results" || phase === "cleaning";
  const cleaning = phase === "cleaning";
  // Só pastas órfãs na seleção: o diálogo fala só da Lixeira; com qualquer outro item (que é apagado para sempre),
  // o aviso das pastas aparece junto do aviso geral.
  const onlyFolders = summary.onlyFolders;

  const onCleanClick = () => {
    if (summary.risky) setConfirmOpen(true);
    else void clean();
  };

  return (
    <TooltipProvider delayDuration={300}>
      <PageShell
        title={t("title")}
        description={phase === "idle" ? t("description") : undefined}
        actions={
          phase === "results" ? (
            <Button variant="outline" onClick={() => void start()}>
              {t("newScan")}
            </Button>
          ) : null
        }
        footer={
          showResults && hasGroups ? (
            <SelectionFooter
              label={t("footer.clean")}
              busy={cleaning}
              busyText={t("footer.cleaning")}
              spinnerLabel={t("footer.cleaningLabel")}
              disabled={cleaning || summary.count === 0}
              onClick={onCleanClick}
            >
              <Trans
                t={t}
                i18nKey="footer.selected"
                count={summary.count}
                values={{ size: formatBytes(summary.bytes) }}
                components={{ strong: <span className="font-semibold text-foreground tabular-nums" /> }}
              />
            </SelectionFooter>
          ) : undefined
        }
      >
        {phase === "idle" ? <DeepScanIdlePanel /> : null}
        {phase === "scanning" ? <DeepScanScanningPanel /> : null}
        {showResults ? <DeepScanResults /> : null}
        {phase === "done" ? <DeepScanDonePanel /> : null}
      </PageShell>

      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={onlyFolders ? t("orphanConfirm.title") : t("confirm.title")}
        descriptionClassName="space-y-2"
        description={
          <>
            {onlyFolders ? null : <p>{t("confirm.description")}</p>}
            {summary.folders ? (
              onlyFolders ? (
                <p>{t("orphanConfirm.description")}</p>
              ) : (
                <StatusMessage tone="warning">{t("orphanConfirm.description")}</StatusMessage>
              )
            ) : null}
          </>
        }
        confirmLabel={
          onlyFolders
            ? t("orphanConfirm.action")
            : summary.bytes > 0
              ? t("confirm.deleteSize", { size: formatBytes(summary.bytes) })
              : t("confirm.deleteItems", { count: summary.count })
        }
        variant="destructive"
        onConfirm={() => void clean()}
      />
    </TooltipProvider>
  );
}
