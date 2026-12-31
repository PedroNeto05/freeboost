import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AppWindow, RefreshCw } from "lucide-react";
import { type ReactNode, useCallback, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { canAsk, MemoryAppRow } from "@/components/cleanup/memory-app-row";
import { EmptyState, ErrorState } from "@/components/layout/query-states";
import { Section, SettingsGroup } from "@/components/layout/section";
import { SelectionFooter } from "@/components/layout/selection-footer";
import { InfoPopover } from "@/components/layout/info-popover";
import { SettingsRow } from "@/components/layout/settings-row";
import { StatusMessage } from "@/components/layout/status-message";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { errorMessage, formatBytes } from "@/lib/format";
import { queries } from "@/lib/queries";
import type { MemoryApp, MemoryCloseResult, MemoryReport } from "@/lib/types";
import { cn } from "@/lib/utils";

/**
 * A aba "Memória RAM" da Limpeza, em pedaços para o PageShell da tela (botão do topo, conteúdo e rodapé).
 * Mede sempre que `active` volta a valer (aba aberta, com a tela à vista), no "Verificar" e depois de fechar.
 * A lista anterior fica na tela até a nova chegar.
 */
export function useMemoryTab(active: boolean): { actions: ReactNode; body: ReactNode; footer: ReactNode } {
  const { t } = useTranslation(["cleanup", "common"]);
  const queryClient = useQueryClient();
  const isAdmin = useQuery({ ...queries.isAdmin, enabled: active }).data;

  // Nada vem marcado.
  const [marked, setMarked] = useState<ReadonlySet<string>>(new Set());
  const [forcing, setForcing] = useState<MemoryApp | null>(null);
  // "stayed": nada fechou; a diferença de RAM livre seria só oscilação.
  const [change, setChange] = useState<{ before: number; after: number } | "stayed" | null>(null);

  const onToggle = useCallback((id: string, on: boolean) => {
    setMarked((previous) => {
      const next = new Set(previous);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }, []);

  const applyResult = (result: MemoryCloseResult) => {
    const previous = queryClient.getQueryData<MemoryReport>(queries.memory.queryKey);
    queryClient.setQueryData<MemoryReport>(queries.memory.queryKey, result.report);
    const wentToBackground = result.report.apps.some(
      (app) => app.stillOpen && !app.hasWindow && previous?.apps.some((old) => old.id === app.id && old.hasWindow),
    );
    setChange(
      result.closed > 0 || wentToBackground
        ? { before: result.freeBeforeBytes, after: result.freeAfterBytes }
        : "stayed",
    );
    setMarked(new Set());
  };
  const onCloseError = (error: unknown) => {
    toast.error(t("memory.report.failed"), { description: errorMessage(error) });
    void query.refetch();
  };
  // Uma verificação em andamento terminaria depois do fechamento, com a lista de antes dele.
  const cancelScan = () => queryClient.cancelQueries({ queryKey: queries.memory.queryKey });
  const close = useMutation({
    mutationFn: api.memoryClose,
    onMutate: cancelScan,
    onSuccess: applyResult,
    onError: onCloseError,
  });
  const force = useMutation({
    mutationFn: (id: string) => api.memoryForceClose([id], true),
    onMutate: cancelScan,
    onSuccess: (result) => {
      applyResult(result);
      // Sem permissão (ex.: app aberto como administrador), ele continua na lista.
      if (result.stillOpen > 0) toast.error(t("memory.report.failed"));
    },
    onError: onCloseError,
  });
  const emptyCache = useMutation({
    mutationFn: api.memoryEmptyCache,
    onSuccess: (result) => {
      toast.success(result.message, { persistent: true });
      void query.refetch();
    },
    onError: (error) => toast.error(t("memory.cache.failed"), { description: errorMessage(error) }),
  });

  const busy = close.isPending || force.isPending || emptyCache.isPending;

  // Com uma ação em andamento, voltar à aba não mede: o resultado dela já traz a lista nova. O `staleTime`
  // (e não o `enabled`) segura isso para o fim da ação não contar como outra abertura.
  const query = useQuery({ ...queries.memory, enabled: active, staleTime: busy ? Infinity : queries.memory.staleTime });
  const report = query.isError ? undefined : query.data;
  const apps = [...(report?.apps ?? [])].sort((a, b) => b.sizeBytes - a.sizeBytes);
  const selected = apps.filter((app) => marked.has(app.id) && canAsk(app));
  const selectedBytes = selected.reduce((sum, app) => sum + app.sizeBytes, 0);

  // Na reabertura o aviso de ganho é de outra hora.
  const [wasActive, setWasActive] = useState(active);
  if (active !== wasActive) {
    setWasActive(active);
    if (active && !busy) setChange(null);
  }
  // O app que saiu da lista perde a marcação: se abrir de novo, não volta marcado.
  const [listed, setListed] = useState(report);
  if (report && report !== listed) {
    setListed(report);
    const next = [...marked].filter((id) => report.apps.some((app) => app.id === id));
    if (next.length !== marked.size) setMarked(new Set(next));
  }

  const actions = (
    <Button
      variant="outline"
      disabled={busy || query.isFetching}
      onClick={() => {
        setChange(null);
        void query.refetch();
      }}
    >
      <RefreshCw className={cn(query.isFetching && "animate-spin")} />
      {t("memory.check")}
    </Button>
  );

  // Só é ganho se der para ver nos valores mostrados.
  const freed = change && change !== "stayed" ? change : null;
  const gained = freed !== null && freed.after > freed.before && formatBytes(freed.after) !== formatBytes(freed.before);

  const stats = report
    ? ([
        ["used", report.usedBytes],
        ["total", report.totalBytes],
        ["free", report.freeBytes],
      ] as const)
    : [];

  const body = (
    <div className="flex flex-col gap-8">
      {report ? (
        <SettingsGroup>
          <div className="flex flex-col gap-3 px-4 py-4">
            <dl className="grid grid-cols-3 gap-4">
              {stats.map(([key, bytes]) => (
                <div key={key} className="min-w-0">
                  <dt className="text-sm text-muted-foreground">{t(`memory.usage.${key}`)}</dt>
                  <dd className="text-lg font-semibold text-foreground tabular-nums">{formatBytes(bytes)}</dd>
                </div>
              ))}
            </dl>
            <Progress
              aria-label={t("memory.usage.used")}
              value={report.totalBytes > 0 ? (report.usedBytes / report.totalBytes) * 100 : 0}
            />
            {freed ? (
              <StatusMessage role="status" tone={gained ? "success" : "warning"} className="tabular-nums">
                {t(gained ? "memory.report.gained" : "memory.report.noGain", {
                  before: formatBytes(freed.before),
                  after: formatBytes(freed.after),
                  size: formatBytes(freed.after - freed.before),
                })}
              </StatusMessage>
            ) : null}
            {/* Na tela, o selo da linha já diz; isto avisa o leitor de tela. */}
            {change === "stayed" && apps.some((app) => app.stillOpen) ? (
              <p role="status" className="sr-only">
                {t("memory.apps.stillOpen")}
              </p>
            ) : null}
          </div>
        </SettingsGroup>
      ) : null}

      <Section
        title={t("memory.apps.title")}
        titleAddon={<InfoPopover label={t("memory.apps.infoLabel")}>{t("memory.apps.hint")}</InfoPopover>}
        grouped={false}
      >
        {query.isError ? (
          <SettingsGroup>
            <ErrorState error={query.error} onRetry={() => void query.refetch()} />
          </SettingsGroup>
        ) : report ? (
          <SettingsGroup>
            {apps.length === 0 ? (
              <EmptyState icon={AppWindow} title={t("memory.apps.empty")} />
            ) : (
              apps.map((app) => (
                <MemoryAppRow
                  key={app.id}
                  app={app}
                  selected={marked.has(app.id)}
                  disabled={busy}
                  onToggle={onToggle}
                  onForce={setForcing}
                />
              ))
            )}
          </SettingsGroup>
        ) : null}
      </Section>

      <SettingsGroup>
        <SettingsRow
          title={t("memory.cache.title")}
          titleAddon={<InfoPopover label={t("memory.cache.infoLabel")}>{t("memory.cache.description")}</InfoPopover>}
          description={isAdmin === false ? t("memory.cache.needsAdmin") : undefined}
          control={
            <Button variant="outline" disabled={busy || isAdmin !== true} onClick={() => emptyCache.mutate()}>
              {emptyCache.isPending ? <Spinner aria-label={t("memory.cache.emptying")} /> : null}
              {t("memory.cache.action")}
            </Button>
          }
        />
      </SettingsGroup>

      <ConfirmDialog
        open={forcing !== null}
        onOpenChange={(open) => !open && setForcing(null)}
        title={t("memory.confirm.title", { name: forcing?.name ?? "" })}
        description={t("memory.confirm.description")}
        confirmLabel={t("memory.apps.force")}
        variant="destructive"
        onConfirm={() => forcing && force.mutate(forcing.id)}
      />
    </div>
  );

  const footer =
    apps.length > 0 ? (
      <SelectionFooter
        label={t("memory.footer.close")}
        busy={close.isPending}
        busyText={t("memory.footer.closing")}
        disabled={busy || selected.length === 0}
        onClick={() => close.mutate(selected.map((app) => app.id))}
      >
        {selected.length === 0 ? (
          t("memory.footer.none")
        ) : (
          <Trans
            t={t}
            i18nKey="memory.footer.selected"
            count={selected.length}
            values={{ size: formatBytes(selectedBytes) }}
            components={{ strong: <span className="font-semibold text-foreground tabular-nums" /> }}
          />
        )}
      </SelectionFooter>
    ) : undefined;

  return { actions, body, footer };
}
