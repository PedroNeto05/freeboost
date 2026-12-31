import { useMutation, useMutationState, useQuery, useQueryClient } from "@tanstack/react-query";
import { Power, RefreshCw } from "lucide-react";
import { type ReactNode, useCallback, useMemo } from "react";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { errorMessage, formatNumber } from "@/lib/format";
import { EmptyState, ErrorState } from "@/components/layout/query-states";
import { SettingsGroup } from "@/components/layout/section";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { INTL_LOCALE } from "@/lib/i18n";
import { useLanguage } from "@/lib/language";
import { queries } from "@/lib/queries";
import type { StartupItem } from "@/lib/types";
import { cn } from "@/lib/utils";
import { StartupRow } from "./startup-row";

const startupKey = queries.startup.queryKey;
const startupToggleKey = [...startupKey, "toggle"] as const;

interface ToggleVars {
  id: string;
  enabled: boolean;
}

export function StartupTab() {
  const { t } = useTranslation(["apps", "common"]);
  const locale = INTL_LOCALE[useLanguage()];
  const queryClient = useQueryClient();
  const startupQuery = useQuery(queries.startup);

  const items = useMemo(() => {
    if (!startupQuery.data) return undefined;
    const collator = new Intl.Collator(locale, { sensitivity: "base" });
    return [...startupQuery.data].sort((a, b) => collator.compare(a.name, b.name));
  }, [startupQuery.data, locale]);
  const activeCount = items?.filter((i) => i.enabled).length ?? 0;

  const toggle = useMutation({
    mutationKey: startupToggleKey,
    mutationFn: ({ id, enabled }: ToggleVars) => api.startupSetEnabled(id, enabled),
    // Atualização otimista: o switch muda na hora; se o backend falhar, volta ao estado anterior.
    onMutate: async ({ id, enabled }) => {
      await queryClient.cancelQueries({ queryKey: startupKey });
      const previous = queryClient.getQueryData<StartupItem[]>(startupKey)?.find((item) => item.id === id);
      queryClient.setQueryData<StartupItem[]>(startupKey, (old) =>
        old?.map((i) => (i.id === id ? { ...i, enabled } : i)),
      );
      return { previous };
    },
    onError: (error, { id }, context) => {
      const previous = context?.previous;
      if (previous) {
        queryClient.setQueryData<StartupItem[]>(startupKey, (old) => old?.map((i) => (i.id === id ? previous : i)));
      }
      toast.error(t("startup.toast.toggleFailed"), { description: errorMessage(error) });
    },
    onSuccess: (updated, { id }) => {
      queryClient.setQueryData<StartupItem[]>(startupKey, (old) => old?.map((i) => (i.id === id ? updated : i)));
      toast.success(t(updated.enabled ? "startup.toast.enabled" : "startup.toast.disabled", { name: updated.name }));
    },
  });

  const { mutate } = toggle;
  const pendingIds = useMutationState({
    filters: { mutationKey: startupToggleKey, status: "pending", exact: true },
    select: (mutation) => (mutation.state.variables as ToggleVars).id,
  });
  const onToggle = useCallback((id: string, enabled: boolean) => mutate({ id, enabled }), [mutate]);

  let list: ReactNode = null;
  if (items && items.length > 0) {
    list = (
      <SettingsGroup>
        {items.map((item) => (
          <StartupRow key={item.id} item={item} busy={pendingIds.includes(item.id)} onToggle={onToggle} />
        ))}
      </SettingsGroup>
    );
  } else if (items) {
    list = (
      <SettingsGroup>
        <EmptyState icon={Power} title={t("startup.empty.title")} />
      </SettingsGroup>
    );
  } else if (startupQuery.isError) {
    list = (
      <SettingsGroup>
        <ErrorState error={startupQuery.error} onRetry={() => void startupQuery.refetch()} />
      </SettingsGroup>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-3">
        {items ? (
          <p className="text-sm text-muted-foreground">
            <Trans
              t={t}
              i18nKey="startup.summary"
              values={{ active: formatNumber(activeCount), total: formatNumber(items.length) }}
              components={{
                num: <span className="font-semibold text-foreground tabular-nums" />,
                total: <span className="tabular-nums" />,
              }}
            />
          </p>
        ) : null}
        <Button
          variant="outline"
          className="ml-auto"
          onClick={() => void startupQuery.refetch()}
          disabled={startupQuery.isFetching}
        >
          <RefreshCw className={cn(startupQuery.isRefetching && "animate-spin")} />
          {t("common:actions.refresh")}
        </Button>
      </div>
      {list}
    </div>
  );
}
