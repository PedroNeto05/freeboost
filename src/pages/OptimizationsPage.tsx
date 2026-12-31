import { type ReactNode, useCallback, useDeferredValue, useMemo, useState } from "react";
import { useIsMutating, useMutation, useMutationState, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { ShieldAlert } from "lucide-react";
import { toast } from "@/lib/toast";
import { ErrorState } from "@/components/layout/query-states";
import { Note } from "@/components/layout/note";
import { PageShell } from "@/components/layout/page-shell";
import { SearchInput } from "@/components/layout/search-input";
import { Section } from "@/components/layout/section";
import { ProtectionOffDialog } from "@/components/restore/protection-off-dialog";
import { ConflictList, TweakRow } from "@/components/tweak-row";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useVisitedTabs } from "@/hooks/use-visited-tabs";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate, queries, REPAIR_RUN_MUTATION_KEY, useRepairRunning } from "@/lib/queries";
import { createRestorePoint, ProtectionOffError } from "@/lib/restore-point";
import {
  dualBootSummary,
  relevantConflicts,
  TWEAK_SECTIONS,
  tweakSection,
  type TweakSectionId,
} from "@/lib/tweak-meta";
import type { ActionResult, AntiCheatStatus, TweakConflict, TweakInfo, TweakKind } from "@/lib/types";
import { useSettings } from "@/stores/settings";
import { useNavigation } from "@/stores/navigation";
import { trackToolRun } from "@/stores/tool-runs";

const TWEAKS_KEY = queries.tweaks.queryKey;
const TOOL_RUN_KEY = ["tweaks", "run"] as const;
const SYSTEM_REPAIR_KEY = [...REPAIR_RUN_MUTATION_KEY, "repair-system"] as const;
type ToolInput = { tweak: TweakInfo; skipRestorePoint?: boolean };

/** Remove acentos e caixa para a busca ("otimizacao" encontra "Otimização"). */
const normalize = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/**
 * Cria ponto de restauração antes de algo perigoso (se a opção estiver ligada). Lança erro se falhar;
 * com a Proteção do Sistema desligada lança `ProtectionOffError` (a página oferece seguir sem ponto).
 */
async function ensureRestorePoint(tweak: TweakInfo, skip: boolean) {
  if (skip || tweak.risk !== "dangerous" || !useSettings.getState().autoRestorePoint) return;
  const toastId = toast.loading(i18n.t("optimizations:restorePoint.creating"));
  try {
    await createRestorePoint(i18n.t("optimizations:restorePoint.description", { name: tweak.name }));
    toast.success(i18n.t("optimizations:restorePoint.created"), { id: toastId });
  } catch (error) {
    toast.dismiss(toastId);
    if (error instanceof ProtectionOffError) throw error;
    throw new Error(i18n.t("optimizations:restorePoint.failed", { error: errorMessage(error) }));
  }
}

interface PendingConfirm {
  tweak: TweakInfo;
  enabled: boolean;
  conflicts: TweakConflict[];
  /** Mostrar o aviso de tweak perigoso / anti-cheat. */
  dangerous: boolean;
  /** Ferramenta "Use com cuidado" (ex.: Redefinir Rede, Remover OneDrive): sempre confirma. */
  caution: boolean;
  systemRepair: boolean;
  /** Desligar "Desativar Isolamento do Núcleo": religar o HVCI é pela tela da Microsoft. */
  hvciOff: boolean;
}

/** Ponto de restauração recusado porque a Proteção do Sistema está desligada. */
interface PendingProtectionOff {
  tweak: TweakInfo;
  enabled: boolean;
  message: string;
}

function addId(set: ReadonlySet<string>, id: string) {
  return new Set(set).add(id);
}
function removeId(set: ReadonlySet<string>, id: string) {
  const next = new Set(set);
  next.delete(id);
  return next;
}

/** O FACEIT AC exige o HVCI; o Riot Vanguard só pode exigir (em alguns PCs). Chave de `hvci.*.<quem>`. */
function hvciRequiredBy(ac: AntiCheatStatus) {
  if (ac.faceit && ac.vanguard) return "both";
  return ac.faceit ? "faceit" : "vanguard";
}

async function openCoreIsolation() {
  try {
    await api.openCoreIsolationSettings();
  } catch (error) {
    toast.error(i18n.t("optimizations:hvci.openFailed"), { description: errorMessage(error) });
  }
}

/** HVCI desligado com FACEIT/Vanguard instalado: manda religar pela tela da Microsoft (ela checa drivers). */
function HvciNotice({ anticheat }: { anticheat: AntiCheatStatus | undefined }) {
  const { t } = useTranslation("optimizations");
  if (!anticheat || !(anticheat.faceit || anticheat.vanguard) || anticheat.hvciRunning !== false) return null;
  const who = hvciRequiredBy(anticheat);
  if (anticheat.hvciEnabled) {
    return (
      <Note icon={ShieldAlert} tone="warning">
        {t(`hvci.pendingRestart.${who}`)}
      </Note>
    );
  }
  return (
    <Note
      icon={ShieldAlert}
      tone="warning"
      action={
        <Button variant="outline" onClick={openCoreIsolation}>
          {t("hvci.openCoreIsolation")}
        </Button>
      }
    >
      {t(`hvci.off.${who}`)}
    </Note>
  );
}

const TWEAK_KINDS: readonly TweakKind[] = ["toggle", "action"];

export default function OptimizationsPage() {
  const { t } = useTranslation(["optimizations", "common", "repair"]);
  const queryClient = useQueryClient();
  const { data: tweaks, isError, error, refetch } = useQuery(queries.tweaks);
  const { data: dualboot } = useQuery(queries.dualboot);
  const { data: anticheat } = useQuery(queries.anticheat);
  const showDangerous = useSettings((s) => s.showDangerous);
  const autoRestorePoint = useSettings((s) => s.autoRestorePoint);
  const repairRunning = useRepairRunning();
  const systemRepairRunning = useIsMutating({ mutationKey: SYSTEM_REPAIR_KEY }) > 0;
  const runningTools = useMutationState({
    filters: { mutationKey: TOOL_RUN_KEY, status: "pending" },
    select: (mutation) => (mutation.state.variables as ToolInput).tweak.id,
  });

  // Aba já aberta fica montada (só escondida): remontar as ~50 linhas de Ajustes custava ~90 ms.
  const kind = useNavigation((s) => s.tabs.optimizations);
  const setTab = useNavigation((s) => s.setTab);
  const visitedKinds = useVisitedTabs(kind);
  const [search, setSearch] = useState("");
  const [disabledOnly, setDisabledOnly] = useState(false);
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  // `confirming` fica preenchido durante a animação de fechar; `confirmOpen` controla o diálogo.
  const [confirming, setConfirming] = useState<PendingConfirm | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [protectionOff, setProtectionOff] = useState<PendingProtectionOff | null>(null);
  const [protectionOffOpen, setProtectionOffOpen] = useState(false);
  const deferredSearch = useDeferredValue(search);

  const showProtectionOff = (pending: PendingProtectionOff) => {
    setProtectionOff(pending);
    setProtectionOffOpen(true);
  };

  // ---------- Toggle (otimista) ----------
  const toggleMutation = useMutation({
    mutationFn: async ({
      tweak,
      enabled,
      skipRestorePoint = false,
    }: {
      tweak: TweakInfo;
      enabled: boolean;
      skipRestorePoint?: boolean;
    }) => {
      if (enabled) await ensureRestorePoint(tweak, skipRestorePoint);
      return api.setTweak(tweak.id, enabled);
    },
    onMutate: async ({ tweak, enabled }) => {
      setBusy((s) => addId(s, tweak.id));
      await queryClient.cancelQueries({ queryKey: TWEAKS_KEY });
      queryClient.setQueryData(TWEAKS_KEY, (old) =>
        old?.map((item) => (item.id === tweak.id ? { ...item, applied: enabled } : item)),
      );
      return { previous: tweak.applied };
    },
    onError: (err, { tweak, enabled }, context) => {
      // `previous` pode ser null (estado desconhecido): `??` cairia no valor otimista.
      queryClient.setQueryData(TWEAKS_KEY, (old) =>
        old?.map((item) =>
          item.id === tweak.id ? { ...item, applied: context ? context.previous : item.applied } : item,
        ),
      );
      if (err instanceof ProtectionOffError) showProtectionOff({ tweak, enabled, message: err.message });
      else toast.error(t("toast.failed", { name: tweak.name }), { description: errorMessage(err) });
    },
    onSuccess: (updated, { tweak, enabled }, context) => {
      queryClient.setQueryData(TWEAKS_KEY, (old) => old?.map((item) => (item.id === updated.id ? updated : item)));
      // Outros itens dependem deste (ex.: hibernação -> "Já feito" da Inicialização Rápida, conflitos).
      void queryClient.invalidateQueries({ queryKey: TWEAKS_KEY });
      // Mexer no HVCI muda o aviso de Integridade de Memória (FACEIT/Vanguard) e o item da tela Hardware.
      if (tweak.id === "core-isolation") void invalidate("anticheat", "hardware");
      const changed = updated.applied === enabled && context?.previous !== enabled;
      if (tweak.id === "core-isolation" && !enabled && updated.applied) {
        // O backend só abriu a tela da Microsoft: religar e reiniciar fica com o usuário.
        toast.info(t("hvci.toastTitle"), {
          id: "hvci-check",
          description: t("hvci.toastDescription"),
          action: { label: t("hvci.check"), onClick: () => void invalidate("tweaks", "anticheat", "hardware") },
        });
      } else if (changed && tweak.requiresRestart) {
        toast.info(t(enabled ? "toast.turnedOn" : "toast.turnedOff", { name: tweak.name }), {
          description: t("toast.restartToApply"),
          persistent: true,
        });
      }
    },
    onSettled: (_data, err, { tweak }) => {
      setBusy((s) => removeId(s, tweak.id));
      // Em erro, o backend pode ter mudado parte do sistema: relê o estado real (no sucesso o onSuccess já relê).
      if (err) void queryClient.invalidateQueries({ queryKey: TWEAKS_KEY });
    },
  });

  // ---------- Ferramentas (ações) ----------
  const actionOptions = {
    mutationFn: async ({ tweak, skipRestorePoint = false }: ToolInput) => {
      await ensureRestorePoint(tweak, skipRestorePoint);
      return trackToolRun(
        tweak.id,
        () => api.runAction(tweak.id),
        ({ ok }) => (ok ? (tweak.id === "disk-cleanup" ? "opened" : "finished") : "failed"),
      );
    },
    onSuccess: (result: ActionResult, { tweak }: ToolInput) => {
      const description = result.restartRequired
        ? `${result.message} ${i18n.t("repair:result.restart")}`
        : result.message;
      if (!result.ok) toast.error(tweak.name, { description });
      else if (result.restartRequired) toast.warning(tweak.name, { description });
      else toast.success(tweak.name, { description, persistent: true });
    },
    onError: (err: unknown, { tweak }: ToolInput) => {
      if (err instanceof ProtectionOffError) showProtectionOff({ tweak, enabled: true, message: err.message });
      else toast.error(t("toast.failed", { name: tweak.name }), { description: errorMessage(err) });
    },
    onSettled: () => {
      // Ex.: depois de remover o OneDrive, ele passa a aparecer como "Já feito" e some dos programas e da inicialização.
      void invalidate("tweaks", "programs", "startup");
    },
  };
  const { mutate: runTool } = useMutation({ ...actionOptions, mutationKey: TOOL_RUN_KEY });
  const { mutate: runSystemRepair } = useMutation({ ...actionOptions, mutationKey: SYSTEM_REPAIR_KEY });

  // Callbacks estáveis (TweakRow é memo; `mutate` do TanStack Query é estável).
  const { mutate: toggleTweak } = toggleMutation;
  const runAction = useCallback(
    (input: ToolInput) => {
      if (input.tweak.id === "repair-system") {
        if (queryClient.isMutating({ mutationKey: REPAIR_RUN_MUTATION_KEY }) === 0) runSystemRepair(input);
      } else if (
        queryClient.isMutating({
          mutationKey: TOOL_RUN_KEY,
          predicate: (mutation) => (mutation.state.variables as ToolInput).tweak.id === input.tweak.id,
        }) === 0
      ) {
        runTool(input);
      }
    },
    [queryClient, runSystemRepair, runTool],
  );

  /**
   * Um único diálogo para tudo: aviso de tweak perigoso (se confirmDangerous estiver ligado), ferramenta
   * "Use com cuidado", religar o HVCI + programas que podem ser afetados (sempre). Sem nada a avisar, aplica direto.
   */
  const apply = useCallback(
    (tweak: TweakInfo, enabled: boolean) => {
      const conflicts = relevantConflicts(tweak, enabled);
      const dangerous = enabled && tweak.risk === "dangerous" && useSettings.getState().confirmDangerous;
      const caution = tweak.kind === "action" && tweak.risk === "caution";
      const systemRepair = tweak.id === "repair-system";
      const hvciOff = tweak.id === "core-isolation" && !enabled;
      if (dangerous || caution || systemRepair || hvciOff || conflicts.length > 0) {
        setConfirming({ tweak, enabled, conflicts, dangerous, caution, systemRepair, hvciOff });
        setConfirmOpen(true);
      } else if (tweak.kind === "toggle") {
        toggleTweak({ tweak, enabled });
      } else {
        runAction({ tweak });
      }
    },
    [toggleTweak, runAction],
  );

  const handleRun = useCallback((tweak: TweakInfo) => apply(tweak, true), [apply]);

  const proceed = () => {
    if (!confirming) return;
    const { tweak, enabled } = confirming;
    if (tweak.kind === "toggle") toggleTweak({ tweak, enabled });
    else runAction({ tweak });
  };

  /** Proteção do Sistema desligada: o usuário escolheu seguir sem ponto de restauração. */
  const proceedWithoutPoint = () => {
    if (!protectionOff) return;
    const { tweak, enabled } = protectionOff;
    if (tweak.kind === "toggle") toggleTweak({ tweak, enabled, skipRestorePoint: true });
    else runAction({ tweak, skipRestorePoint: true });
  };

  // ---------- Filtros ----------
  const counts = useMemo(() => {
    const toggles = tweaks?.filter((item) => item.kind === "toggle") ?? [];
    return {
      toggles: toggles.length,
      actions: (tweaks?.length ?? 0) - toggles.length,
      active: toggles.filter((item) => item.applied === true).length,
    };
  }, [tweaks]);

  /** Tweaks visíveis de cada aba, agrupados por seção (na ordem de TWEAK_SECTIONS). */
  const sectionsByKind = useMemo(() => {
    const query = normalize(deferredSearch.trim());
    const build = (of: TweakKind) => {
      const bySection = new Map<TweakSectionId, TweakInfo[]>();
      for (const tweak of tweaks ?? []) {
        if (tweak.kind !== of) continue;
        if (of === "toggle" && disabledOnly && tweak.applied !== false) continue;
        // Perigosos escondidos nas Configurações continuam visíveis se estiverem ativos (para poder desligar).
        if (!showDangerous && tweak.risk === "dangerous" && tweak.applied !== true) continue;
        if (query && !normalize(`${tweak.name} ${tweak.description}`).includes(query)) continue;
        const id = tweakSection(tweak, dualboot);
        const list = bySection.get(id);
        if (list) list.push(tweak);
        else bySection.set(id, [tweak]);
      }
      return TWEAK_SECTIONS.flatMap((id) => {
        const items = bySection.get(id);
        if (!items) return [];
        const description = id === "dualboot" && dualboot ? dualBootSummary(dualboot, t) : undefined;
        return [{ id, label: t(`sections.${id}.label`), description, items }];
      });
    };
    return { toggle: build("toggle"), action: build("action") };
  }, [tweaks, dualboot, showDangerous, disabledOnly, deferredSearch, t]);

  const hasSearch = search.trim() !== "";

  const subtitle =
    kind === "toggle" && tweaks ? t("subtitle.withCount", { active: counts.active, total: counts.toggles }) : undefined;

  const renderList = (k: TweakKind): ReactNode => {
    const sections = sectionsByKind[k];
    if (isError && !tweaks) {
      return (
        <ErrorState
          className="border"
          icon={null}
          retryIcon={false}
          title={t("empty.loadFailed")}
          error={error}
          onRetry={() => void refetch()}
        />
      );
    }
    if (tweaks && sections.length === 0) {
      const filteredDisabled = k === "toggle" && disabledOnly;
      return (
        <Empty className="border">
          <EmptyHeader>
            <EmptyTitle>
              {hasSearch
                ? t("empty.noMatch", { query: search.trim() })
                : t(filteredDisabled ? "empty.noDisabled" : "empty.noneInTab")}
            </EmptyTitle>
          </EmptyHeader>
          {hasSearch ? (
            <EmptyContent>
              <Button variant="outline" onClick={() => setSearch("")}>
                {t("empty.clearSearch")}
              </Button>
            </EmptyContent>
          ) : null}
        </Empty>
      );
    }
    return sections.map((section) => (
      <Section key={section.id} title={section.label} description={section.description}>
        {section.items.map((tweak) => (
          <TweakRow
            key={tweak.id}
            tweak={tweak}
            busy={
              tweak.id === "repair-system" ? systemRepairRunning : busy.has(tweak.id) || runningTools.includes(tweak.id)
            }
            blocked={tweak.id === "repair-system" && repairRunning}
            onToggle={apply}
            onRun={handleRun}
          />
        ))}
      </Section>
    ));
  };

  return (
    <PageShell
      title={t("title")}
      description={subtitle}
      actions={
        <SearchInput
          value={search}
          onChange={setSearch}
          placeholder={t("search.placeholder")}
          label={t("search.label")}
          className="w-60"
        />
      }
    >
      {/* Ajustes e Ferramentas trocam a lista inteira: Tabs com painéis de verdade. */}
      <Tabs value={kind} onValueChange={(value) => setTab("optimizations", value as TweakKind)} className="gap-8">
        <div className="-mt-2 flex flex-col gap-4">
          <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
            <TabsList>
              <TabsTrigger value="toggle" className="px-4">
                {t("tabs.toggle")}
                <span className="text-xs font-normal text-muted-foreground tabular-nums">
                  {tweaks ? counts.toggles : ""}
                </span>
              </TabsTrigger>
              <TabsTrigger value="action" className="px-4">
                {t("tabs.action")}
                <span className="text-xs font-normal text-muted-foreground tabular-nums">
                  {tweaks ? counts.actions : ""}
                </span>
              </TabsTrigger>
            </TabsList>
            {kind === "toggle" && tweaks ? (
              <label className="flex min-h-10 cursor-pointer items-center gap-2 rounded-md px-2 text-sm hover:bg-muted">
                <Switch checked={disabledOnly} onCheckedChange={setDisabledOnly} />
                {t("filter.disabledOnly")}
              </label>
            ) : null}
          </div>
          <HvciNotice anticheat={anticheat} />
        </div>

        {TWEAK_KINDS.map((k) => (
          <TabsContent
            key={k}
            value={k}
            forceMount={visitedKinds.has(k) ? true : undefined}
            hidden={kind !== k}
            className="flex flex-col gap-8"
          >
            {visitedKinds.has(k) ? renderList(k) : null}
          </TabsContent>
        ))}
      </Tabs>

      {/* Confirmação única: tweak perigoso + programas afetados */}
      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        className="sm:max-w-md!"
        title={
          confirming?.hvciOff
            ? t("confirm.hvciTitle")
            : confirming?.dangerous || confirming?.caution || confirming?.systemRepair
              ? t(confirming.tweak.kind === "action" ? "confirm.runTitle" : "confirm.enableTitle", {
                  name: confirming.tweak.name,
                })
              : t("confirm.conflictsTitle")
        }
        descriptionClassName="flex flex-col gap-3"
        description={
          <>
            {confirming?.hvciOff ? <p>{t("confirm.hvciBody")}</p> : null}
            {confirming?.dangerous ? (
              <p>
                {confirming.tweak.anticheatWarning ?? t("confirm.dangerousFallback")}
                {autoRestorePoint ? ` ${t("confirm.restorePointNote")}` : null}
              </p>
            ) : null}
            {confirming?.caution ? (
              <p>
                <span className="font-medium text-warning">{t("confirm.cautionLabel")}</span>{" "}
                {confirming.tweak.details || confirming.tweak.description}
              </p>
            ) : null}
            {confirming?.systemRepair ? (
              <p>
                {t("confirm.systemRepairDuration")} {t("repair:confirm.scanAdvice")}
              </p>
            ) : null}
            {confirming?.conflicts.length ? (
              <div className="flex flex-col gap-2 rounded-lg bg-muted/50 p-3 text-[13px]">
                {confirming.dangerous || confirming.caution || confirming.systemRepair ? (
                  <p className="font-medium text-foreground">{t("confirm.conflictsHeading")}</p>
                ) : (
                  <p>
                    {t(confirming.enabled ? "confirm.whenEnabling" : "confirm.whenDisabling", {
                      name: confirming.tweak.name,
                    })}
                  </p>
                )}
                <ConflictList conflicts={confirming.conflicts} />
              </div>
            ) : null}
          </>
        }
        confirmLabel={
          confirming?.hvciOff
            ? t("confirm.openWindowsSecurity")
            : confirming?.conflicts.length
              ? t("confirm.proceedAnyway")
              : t(confirming?.tweak.kind === "action" ? "confirm.understandRun" : "confirm.understandEnable")
        }
        variant={confirming?.dangerous ? "destructive" : "default"}
        onConfirm={proceed}
      />

      <ProtectionOffDialog
        open={protectionOffOpen}
        onOpenChange={setProtectionOffOpen}
        message={protectionOff?.message ?? ""}
        continueLabel={t(
          protectionOff?.tweak.kind === "action" ? "confirm.runWithoutPoint" : "confirm.enableWithoutPoint",
        )}
        onContinue={proceedWithoutPoint}
      />
    </PageShell>
  );
}
