import { useMutation, useQuery } from "@tanstack/react-query";
import { Info, PackageOpen, RefreshCw, SearchX } from "lucide-react";
import { type ReactNode, useCallback, useDeferredValue, useEffect, useMemo, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { errorMessage, formatNumber } from "@/lib/format";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { EmptyState, ErrorState } from "@/components/layout/query-states";
import { InfoPopover } from "@/components/layout/info-popover";
import { SearchInput } from "@/components/layout/search-input";
import { SettingsGroup } from "@/components/layout/section";
import { VirtualSettingsList } from "@/components/layout/virtual-settings-list";
import { Button } from "@/components/ui/button";
import { RadioGroup } from "@/components/ui/radio-group";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { api } from "@/lib/api";
import { INTL_LOCALE } from "@/lib/i18n";
import { useLanguage } from "@/lib/language";
import { queries } from "@/lib/queries";
import { filterByNameOrPublisher } from "@/lib/search";
import type { InstalledProgram, ProgramKind } from "@/lib/types";
import { isRemovalCandidate, STALE_DAYS, usageRank } from "@/lib/usage";
import { cn } from "@/lib/utils";
import { armRefreshOnFocus, listenUninstallFinished, useUninstallBatch } from "@/stores/uninstall-batch";
import { ProgramRow } from "./program-row";
import { UninstallBatchDialog } from "./uninstall-batch-dialog";
import { useSelectedPrograms } from "./uninstall-batch-footer";
import { AutomaticOptions, ModeOption, type UninstallMode, useUninstallMode } from "./uninstall-mode-option";
import { StatusMessage } from "@/components/layout/status-message";
import { useLeftoversStore } from "@/stores/leftovers";

/** Aviso extra na confirmação quando o item não é um programa comum (chave em `apps:programs.confirm`). */
const KIND_WARNING: Partial<Record<ProgramKind, "runtimeWarning" | "driverWarning">> = {
  runtime: "runtimeWarning",
  driver: "driverWarning",
};

type SortMode = "usage" | "name" | "size";

/** Altura típica de uma linha (min-h-14 + descrição de 1 linha); a real é medida. */
const PROGRAM_ROW_ESTIMATE = 61;
const programKey = (p: InstalledProgram) => p.id;

type Sorter = (a: InstalledProgram, b: InstalledProgram) => number;

function sorter(mode: SortMode, collator: Intl.Collator): Sorter {
  switch (mode) {
    case "usage":
      return (a, b) => usageRank(a) - usageRank(b) || collator.compare(a.name, b.name);
    case "name":
      return (a, b) => collator.compare(a.name, b.name);
    case "size":
      return (a, b) => (b.sizeBytes ?? 0) - (a.sizeBytes ?? 0) || collator.compare(a.name, b.name);
  }
}

export function ProgramsTab() {
  const { t } = useTranslation(["apps", "common"]);
  const locale = INTL_LOCALE[useLanguage()];
  const collator = useMemo(() => new Intl.Collator(locale, { sensitivity: "base" }), [locale]);
  const programsQuery = useQuery(queries.programs);
  const report = programsQuery.data;
  const [search, setSearch] = useState("");
  const deferredSearch = useDeferredValue(search);
  const [sort, setSort] = useState<SortMode>("usage");
  const [confirm, setConfirm] = useState<InstalledProgram | null>(null);

  const uninstall = useMutation({
    mutationFn: async ({ program, complete }: { program: InstalledProgram; complete: boolean }) => {
      // Marca antes de abrir: o evento de fim pode chegar antes da resposta.
      useUninstallBatch.getState().openSingle(program.id);
      await listenUninstallFinished();
      return api.programsUninstall(program.id, complete);
    },
    onSuccess: (result, { program }) => {
      if (!result.ok) {
        useUninstallBatch.getState().closeSingle(program.id);
        toast.error(t("programs.toast.openFailed"), { description: result.message });
        return;
      }
      toast.success(result.message, { description: t("programs.toast.openedHint"), persistent: true });
      armRefreshOnFocus();
    },
    onError: (error, { program }) => {
      useUninstallBatch.getState().closeSingle(program.id);
      toast.error(t("programs.toast.openFailed"), { description: errorMessage(error) });
    },
  });

  const programs = report?.programs;
  const visible = useMemo(() => {
    if (!programs) return undefined;
    return [...filterByNameOrPublisher(programs, deferredSearch, locale)].sort(sorter(sort, collator));
  }, [programs, deferredSearch, sort, locale, collator]);

  const candidates = useMemo(() => programs?.filter((p) => isRemovalCandidate(p)).length ?? 0, [programs]);
  const { mutate } = uninstall;
  const onUninstall = useCallback((p: InstalledProgram) => setConfirm(p), []);

  const selected = useUninstallBatch((s) => s.selected);
  const toggle = useUninstallBatch((s) => s.toggle);
  const batching = useUninstallBatch((s) => s.run !== null);
  const confirming = useUninstallBatch((s) => s.confirming);
  const single = useUninstallBatch((s) => s.single);
  const automaticSingle = useUninstallBatch((s) => s.automaticSingle);
  const reviewing = useLeftoversStore((s) => s.phase !== "idle");
  const selectedPrograms = useSelectedPrograms();
  useEffect(() => {
    if (programs) useUninstallBatch.getState().prune(programs);
  }, [programs]);

  const busy = uninstall.isPending || batching || automaticSingle != null || reviewing;
  const renderProgram = useCallback(
    (p: InstalledProgram) => (
      <ProgramRow
        program={p}
        checked={selected.has(p.id)}
        disabled={busy}
        uninstalling={single.has(p.id)}
        onToggle={toggle}
        onUninstall={onUninstall}
      />
    ),
    [selected, busy, single, toggle, onUninstall],
  );

  // Um só marcado no rodapé usa o mesmo diálogo do botão da linha.
  const fromFooter = confirming && selectedPrograms.length === 1;
  const target = fromFooter ? selectedPrograms[0] : confirm;
  const closeConfirm = () => {
    setConfirm(null);
    useUninstallBatch.setState({ confirming: false });
  };
  // Ao fechar, o diálogo ainda está na animação: nada nele muda. O programa fica o último e o modo só volta
  // para Normal na próxima abertura.
  const confirmOpen = target != null;
  const [shown, setShown] = useState(target);
  if (target && shown !== target) setShown(target);
  const [automaticLocked, setAutomaticLocked] = useState(single.size > 0);
  if (confirmOpen && automaticLocked !== single.size > 0) setAutomaticLocked(single.size > 0);
  const { mode, setMode, options, setOptions } = useUninstallMode(confirmOpen);
  const blocked = shown?.completeBlocked;
  const warning = shown ? KIND_WARNING[shown.kind] : undefined;

  let list: ReactNode = null;
  if (visible && visible.length > 0) {
    list = (
      <SettingsGroup>
        <VirtualSettingsList
          items={visible}
          getKey={programKey}
          renderItem={renderProgram}
          estimateSize={PROGRAM_ROW_ESTIMATE}
          aria-label={t("programs.listLabel")}
        />
      </SettingsGroup>
    );
  } else if (visible && programs && programs.length > 0) {
    list = (
      <SettingsGroup>
        <EmptyState
          icon={SearchX}
          title={t("programs.noneFound")}
          description={t("search.noMatch", { query: search })}
        />
      </SettingsGroup>
    );
  } else if (visible) {
    list = (
      <SettingsGroup>
        <EmptyState icon={PackageOpen} title={t("programs.noneFound")} />
      </SettingsGroup>
    );
  } else if (programsQuery.isError) {
    list = (
      <SettingsGroup>
        <ErrorState error={programsQuery.error} onRetry={() => void programsQuery.refetch()} />
      </SettingsGroup>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-3">
        {programs ? (
          <div className="flex items-center gap-1.5 text-sm text-muted-foreground">
            <p>
              {candidates > 0 ? (
                <Trans
                  t={t}
                  i18nKey="programs.summary.candidates"
                  count={candidates}
                  values={{ days: formatNumber(STALE_DAYS) }}
                  components={{ num: <span className="font-semibold text-warning tabular-nums" /> }}
                />
              ) : (
                t("programs.summary.allRecent")
              )}
            </p>
            <InfoPopover label={t("programs.info.label")}>{t("programs.info.source")}</InfoPopover>
          </div>
        ) : null}
        <Button
          variant="outline"
          className="ml-auto"
          onClick={() => void programsQuery.refetch()}
          disabled={programsQuery.isFetching}
        >
          <RefreshCw className={cn(programsQuery.isRefetching && "animate-spin")} />
          {t("common:actions.refresh")}
        </Button>
      </div>

      {report && (!report.trackingEnabled || !report.prefetchRead) ? (
        <p className="flex items-start gap-2 text-xs text-muted-foreground">
          <Info className="mt-0.5 size-3.5 shrink-0" />
          <span>{t(!report.trackingEnabled ? "programs.info.trackingOff" : "programs.info.needsAdmin")}</span>
        </p>
      ) : null}

      <div className="flex flex-wrap items-center gap-2">
        <SearchInput
          value={search}
          onChange={setSearch}
          placeholder={t("search.placeholder")}
          label={t("programs.searchLabel")}
          className="min-w-56 flex-1"
        />
        <ToggleGroup
          type="single"
          variant="outline"
          spacing={0}
          value={sort}
          onValueChange={(v) => v && setSort(v as SortMode)}
          aria-label={t("programs.sortLabel")}
        >
          <ToggleGroupItem value="usage" className="px-3">
            {t("programs.sort.usage")}
          </ToggleGroupItem>
          <ToggleGroupItem value="size" className="px-3">
            {t("programs.sort.size")}
          </ToggleGroupItem>
          <ToggleGroupItem value="name" className="px-3">
            {t("programs.sort.name")}
          </ToggleGroupItem>
        </ToggleGroup>
      </div>

      {list}

      <UninstallBatchDialog programs={selectedPrograms} />

      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={(open) => !open && closeConfirm()}
        title={t("programs.confirm.title", { name: shown?.name ?? "" })}
        description={mode === "automatic" ? t("programs.automatic.closeApps") : undefined}
        confirmLabel={t(mode === "automatic" ? "programs.uninstall" : "programs.confirm.open")}
        variant="destructive"
        disabled={mode === "automatic" && automaticLocked}
        className="max-h-[calc(100svh-2rem)] overflow-y-auto"
        onConfirm={() => {
          if (target && mode === "automatic") {
            useUninstallBatch
              .getState()
              .start([{ id: target.id, name: target.name, complete: false, automatic: options }]);
          } else if (target) {
            mutate({ program: target, complete: mode === "complete" });
          }
          if (fromFooter) useUninstallBatch.getState().clearSelection();
          closeConfirm();
        }}
      >
        {warning ? <StatusMessage tone="warning">{t(`programs.confirm.${warning}`)}</StatusMessage> : null}
        <RadioGroup
          value={mode}
          onValueChange={(v) => setMode(v as UninstallMode)}
          aria-label={t("programs.confirm.modeLabel")}
        >
          <ModeOption mode="normal" />
          <ModeOption
            mode="complete"
            hint={blocked ? t(`programs.confirm.blocked.${blocked}`) : t("programs.confirm.completeHint")}
            disabled={blocked != null}
          />
          <ModeOption
            mode="automatic"
            hint={automaticLocked ? t("programs.batch.busy") : undefined}
            disabled={automaticLocked}
          />
        </RadioGroup>
        {mode === "automatic" && shown ? (
          <AutomaticOptions programs={[shown]} options={options} onChange={setOptions} />
        ) : null}
      </ConfirmDialog>
    </div>
  );
}
