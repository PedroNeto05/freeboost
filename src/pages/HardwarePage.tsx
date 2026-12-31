import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { RefreshCw, SearchX, ShieldAlert, TriangleAlert } from "lucide-react";
import { ErrorState } from "@/components/layout/query-states";
import { CheckRow } from "@/components/hardware/check-row";
import { Diagnostics } from "@/components/hardware/diagnostics";
import { CATEGORIES } from "@/components/hardware/hardware-meta";
import { Note } from "@/components/layout/note";
import { PageShell } from "@/components/layout/page-shell";
import { Section } from "@/components/layout/section";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { Spinner } from "@/components/ui/spinner";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { api } from "@/lib/api";
import { errorMessage, formatNumber } from "@/lib/format";
import { invalidate, queries } from "@/lib/queries";
import type { CheckStatus } from "@/lib/types";

type Filter = "all" | CheckStatus;

/** Ordem dos filtros; o rótulo vem de `t(`filter.${id}`)`. */
const FILTERS: readonly Filter[] = ["all", "improve", "unknown", "ok", "tip"];

export default function HardwarePage() {
  const { t } = useTranslation(["hardware", "common"]);
  const queryClient = useQueryClient();
  const { data: report, error, isError, isFetching } = useQuery(queries.hardware);
  const [filter, setFilter] = useState<Filter>("all");

  const counts = useMemo(() => {
    const c: Record<Filter, number> = { all: 0, improve: 0, unknown: 0, ok: 0, tip: 0 };
    for (const check of report?.checks ?? []) {
      c.all += 1;
      c[check.status] += 1;
    }
    return c;
  }, [report]);

  const improvements = report?.checks.filter((check) => check.status === "improve") ?? [];

  // No geral, as melhorias aparecem juntas antes das demais checagens.
  const groups = useMemo(() => {
    const visible = (report?.checks ?? []).filter((c) =>
      filter === "all" ? c.status !== "improve" : c.status === filter,
    );
    return CATEGORIES.map((id) => ({ id, checks: visible.filter((c) => c.category === id) })).filter(
      (g) => g.checks.length > 0,
    );
  }, [report, filter]);

  const description =
    (report &&
      [report.motherboard, report.bios && t("biosVersion", { version: report.bios })].filter(Boolean).join(" · ")) ||
    undefined;

  const scanHardware = () => queryClient.fetchQuery({ ...queries.hardware, staleTime: 0 });
  // Reanalisar é ação do usuário: refaz também a detecção de dual boot (fica em cache no backend desde a abertura).
  // Ela vem primeiro porque a análise de hardware lê esse cache (aviso de relógio em UTC).
  const reanalyze = useMutation({
    mutationFn: async () => {
      const dual = await api.dualbootInfo(true).catch(() => undefined);
      const before = queryClient.getQueryData(queries.dualboot.queryKey);
      if (dual?.scanned && JSON.stringify(dual) !== JSON.stringify(before)) {
        queryClient.setQueryData(queries.dualboot.queryKey, dual);
        // A seção "Dual boot" e os conflitos das Otimizações dependem dele.
        void invalidate("tweaks");
      }
      await scanHardware();
    },
  });
  const busy = isFetching || reanalyze.isPending;
  const rescanning = reanalyze.isPending || (report !== undefined && isFetching);

  const reanalyzeButton = (
    <Button variant="outline" onClick={() => reanalyze.mutate()} disabled={busy}>
      {rescanning ? <Spinner aria-label={t("rescanningLabel")} /> : <RefreshCw />}
      {t("rescan")}
    </Button>
  );

  return (
    <PageShell title={t("title")} description={description} actions={reanalyzeButton}>
      {!report ? (
        isError ? (
          <ErrorState
            className="border"
            icon={ShieldAlert}
            retryIcon={false}
            title={t("scan.failedTitle")}
            error={error}
            onRetry={() => void scanHardware().catch(() => {})}
          />
        ) : null
      ) : (
        <>
          {isError ? (
            <Note tone="warning" icon={TriangleAlert}>
              {t("scan.rescanFailed", { error: errorMessage(error) })}
            </Note>
          ) : null}

          {/* Só filtra a lista abaixo (não há painéis): ToggleGroup, não Tabs. */}
          <ToggleGroup
            type="single"
            variant="outline"
            spacing={0}
            value={filter}
            onValueChange={(v) => v && setFilter(v as Filter)}
            aria-label={t("filter.ariaLabel")}
            className="flex-wrap justify-start"
          >
            {FILTERS.map((f) => (
              <ToggleGroupItem key={f} value={f} className="min-h-10 gap-1.5 px-3">
                {t(`filter.${f}`)}
                <span className="text-xs text-muted-foreground tabular-nums">{formatNumber(counts[f])}</span>
              </ToggleGroupItem>
            ))}
          </ToggleGroup>

          {filter === "all" && improvements.length > 0 ? (
            <Section title={t("improvementsTitle")}>
              {improvements.map((check) => (
                <CheckRow key={check.id} check={check} />
              ))}
            </Section>
          ) : null}

          {counts[filter] === 0 ? (
            <Empty className="border">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <SearchX />
                </EmptyMedia>
                <EmptyTitle>{t("filter.emptyTitle")}</EmptyTitle>
              </EmptyHeader>
              <EmptyContent>
                <Button variant="outline" onClick={() => setFilter("all")}>
                  {t("filter.showAll")}
                </Button>
              </EmptyContent>
            </Empty>
          ) : (
            groups.map((group) => (
              <Section key={group.id} title={t(`category.${group.id}`)}>
                {group.checks.map((check) => (
                  <CheckRow key={check.id} check={check} />
                ))}
              </Section>
            ))
          )}
        </>
      )}
      <Diagnostics />
    </PageShell>
  );
}
