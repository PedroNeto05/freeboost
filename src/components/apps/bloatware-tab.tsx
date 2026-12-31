import { useMutation, useQuery } from "@tanstack/react-query";
import { PackageX, SearchX } from "lucide-react";
import {
  type Dispatch,
  type ReactNode,
  type SetStateAction,
  useCallback,
  useDeferredValue,
  useMemo,
  useState,
} from "react";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { errorMessage, formatNumber } from "@/lib/format";
import { EmptyState, ErrorState } from "@/components/layout/query-states";
import { SearchInput } from "@/components/layout/search-input";
import { SettingsGroup } from "@/components/layout/section";
import { SelectionFooter } from "@/components/layout/selection-footer";
import { VirtualSettingsList } from "@/components/layout/virtual-settings-list";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { INTL_LOCALE } from "@/lib/i18n";
import { useLanguage } from "@/lib/language";
import { invalidate, queries } from "@/lib/queries";
import { filterByNameOrPublisher } from "@/lib/search";
import type { AppxApp } from "@/lib/types";
import { AppRow } from "./app-row";

/** Altura típica de uma linha (min-h-14 + descrição de 1 linha); a real é medida. */
const APP_ROW_ESTIMATE = 61;
const appKey = (app: AppxApp) => app.id;

/** null = ainda não mexeu: usa os recomendados. */
export type BloatSelection = ReadonlySet<string> | null;

const recommendedIds = (apps: AppxApp[]) => new Set(apps.filter((a) => a.recommendedRemove).map((a) => a.id));

/** Estado da remoção de bloatware (lista ordenada, seleção efetiva, mutação e confirmação). */
export function useBloatware(selection: BloatSelection, onSelectionChange: Dispatch<SetStateAction<BloatSelection>>) {
  const { t } = useTranslation("apps");
  const locale = INTL_LOCALE[useLanguage()];
  const appsQuery = useQuery(queries.apps);
  const [confirmOpen, setConfirmOpen] = useState(false);

  const apps = useMemo(() => {
    if (!appsQuery.data) return undefined;
    const collator = new Intl.Collator(locale, { sensitivity: "base" });
    return [...appsQuery.data].sort(
      (a, b) => Number(b.recommendedRemove) - Number(a.recommendedRemove) || collator.compare(a.name, b.name),
    );
  }, [appsQuery.data, locale]);

  const effective = useMemo(() => selection ?? recommendedIds(apps ?? []), [selection, apps]);
  const selectedApps = useMemo(() => (apps ?? []).filter((a) => effective.has(a.id)), [apps, effective]);

  const remove = useMutation({
    mutationFn: (ids: string[]) => api.appsRemove(ids),
    onSuccess: (result) => {
      if (result.ok) toast.success(t("bloatware.toast.removed"), { description: result.message || undefined });
      else toast.error(t("bloatware.toast.partial"), { description: result.message });
      onSelectionChange(null);
    },
    onError: (error) => toast.error(t("bloatware.toast.failed"), { description: errorMessage(error) }),
    // Apps da Store entram nas detecções das Otimizações (ex.: Copilot "Já feito", conflitos com Xbox/Phone Link).
    onSettled: () => invalidate("apps", "tweaks"),
  });

  return { appsQuery, apps, locale, effective, selectedApps, remove, confirmOpen, setConfirmOpen, onSelectionChange };
}

type Bloatware = ReturnType<typeof useBloatware>;

/** Rodapé fixo da aba (total selecionado + botão remover). */
export function BloatwareFooter({ state }: { state: Bloatware }) {
  const { t } = useTranslation("apps");
  const { apps, selectedApps, remove, setConfirmOpen } = state;
  if (!apps || apps.length === 0) return null;
  const busy = remove.isPending;
  return (
    <SelectionFooter
      label={t("bloatware.removeCount", { count: selectedApps.length })}
      busy={busy}
      busyText={t("bloatware.removing")}
      disabled={busy || selectedApps.length === 0}
      variant="destructive"
      className="px-4"
      onClick={() => setConfirmOpen(true)}
    >
      <Trans
        t={t}
        i18nKey="bloatware.selected"
        count={apps.length}
        values={{ selected: formatNumber(selectedApps.length) }}
        components={{ num: <span className="font-semibold text-foreground tabular-nums" /> }}
      />
    </SelectionFooter>
  );
}

export function BloatwareTab({ state }: { state: Bloatware }) {
  const { t } = useTranslation(["apps", "common"]);
  const { appsQuery, apps, locale, effective, selectedApps, remove, confirmOpen, setConfirmOpen, onSelectionChange } =
    state;
  const [search, setSearch] = useState("");
  const deferredSearch = useDeferredValue(search);
  const busy = remove.isPending;

  const visible = useMemo(
    () => apps && filterByNameOrPublisher(apps, deferredSearch, locale),
    [apps, deferredSearch, locale],
  );

  // Atualização funcional: o callback fica estável e só a linha clicada re-renderiza.
  const onToggle = useCallback(
    (id: string) =>
      onSelectionChange((prev) => {
        const next = new Set(prev ?? recommendedIds(apps ?? []));
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      }),
    [apps, onSelectionChange],
  );

  const renderApp = useCallback(
    (app: AppxApp) => <AppRow app={app} checked={effective.has(app.id)} disabled={busy} onToggle={onToggle} />,
    [effective, busy, onToggle],
  );

  let list: ReactNode = null;
  if (visible && visible.length > 0) {
    list = (
      <SettingsGroup>
        <VirtualSettingsList
          items={visible}
          getKey={appKey}
          renderItem={renderApp}
          estimateSize={APP_ROW_ESTIMATE}
          aria-label={t("bloatware.listLabel")}
        />
      </SettingsGroup>
    );
  } else if (visible && apps && apps.length > 0) {
    list = (
      <SettingsGroup>
        <EmptyState
          icon={SearchX}
          title={t("bloatware.noneFound")}
          description={t("search.noMatch", { query: search })}
        />
      </SettingsGroup>
    );
  } else if (visible) {
    list = (
      <SettingsGroup>
        <EmptyState icon={PackageX} title={t("bloatware.empty.title")} />
      </SettingsGroup>
    );
  } else if (appsQuery.isError) {
    list = (
      <SettingsGroup>
        <ErrorState error={appsQuery.error} onRetry={() => void appsQuery.refetch()} />
      </SettingsGroup>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <SearchInput
          value={search}
          onChange={setSearch}
          placeholder={t("search.placeholder")}
          label={t("bloatware.searchLabel")}
          className="min-w-56 flex-1"
        />
        <Button
          variant="outline"
          onClick={() => onSelectionChange(new Set([...effective, ...recommendedIds(apps ?? [])]))}
          disabled={busy || !apps}
        >
          {t("bloatware.selectRecommended")}
        </Button>
        <Button variant="ghost" onClick={() => onSelectionChange(new Set())} disabled={busy || effective.size === 0}>
          {t("bloatware.clearAll")}
        </Button>
      </div>

      {list}

      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={t("bloatware.confirm.title", { count: selectedApps.length })}
        description={t("bloatware.confirm.description")}
        confirmLabel={t("bloatware.confirm.remove")}
        variant="destructive"
        onConfirm={() => remove.mutate(selectedApps.map((a) => a.id))}
      />
    </div>
  );
}
