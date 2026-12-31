import { useMemo, useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { ProtectionOffDialog } from "@/components/restore/protection-off-dialog";
import { ConflictList } from "@/components/tweak-row";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "@/components/ui/sheet";
import { OperationProgress } from "@/components/layout/operation-progress";
import { withOperation } from "@/lib/operation-progress";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import { invalidate, queries } from "@/lib/queries";
import { createRestorePoint, ProtectionOffError } from "@/lib/restore-point";
import { hasWarning, relevantConflicts } from "@/lib/tweak-meta";
import type { ApplyReport, TweakInfo, TweakProfile } from "@/lib/types";
import { useSettings } from "@/stores/settings";
import { StatusMessage } from "@/components/layout/status-message";

type Phase = "idle" | "restore" | "apply";

interface ProfilePreviewProps {
  profile: TweakProfile;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/** Painel lateral: tudo o que o perfil muda, com seleção item a item, e o botão de aplicar. */
export function ProfilePreview({ profile, open, onOpenChange }: ProfilePreviewProps) {
  const { t } = useTranslation(["profiles", "common"]);
  const { data: tweaks, isError, error: tweaksError, refetch } = useQuery(queries.tweaks);
  const [overrides, setOverrides] = useState<Record<string, boolean>>({});
  const [restorePoint, setRestorePoint] = useState(() => useSettings.getState().autoRestorePoint);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [phase, setPhase] = useState<Phase>("idle");
  const [report, setReport] = useState<ApplyReport | null>(null);
  /** Mensagem do backend quando a Proteção do Sistema está desligada (diálogo para seguir sem ponto). */
  const [protectionOff, setProtectionOff] = useState<string | null>(null);

  const { pending, alreadyActive, locked, actions, doneActions } = useMemo(() => {
    const byId = new Map((tweaks ?? []).map((tw) => [tw.id, tw]));
    const toggles = profile.enable.flatMap((id) => {
      const tw = byId.get(id);
      return tw && tw.kind === "toggle" ? [tw] : [];
    });
    const allActions = profile.actions.flatMap((id) => {
      const tw = byId.get(id);
      return tw ? [tw] : [];
    });
    return {
      // Toggles "já feitos" vêm do backend com applied = true, então caem em alreadyActive.
      // Bloqueados neste PC (ex.: GPU sem HAGS) não dá para ativar: ficam fora da seleção.
      pending: toggles.filter((tw) => tw.applied !== true && !tw.locked),
      alreadyActive: toggles.filter((tw) => tw.applied === true),
      locked: toggles.filter((tw) => tw.applied !== true && tw.locked),
      // Ferramenta "já feita" (ex.: OneDrive já removido) não roda de novo.
      actions: allActions.filter((tw) => !tw.alreadyDone),
      doneActions: allActions.filter((tw) => tw.alreadyDone),
    };
  }, [tweaks, profile]);

  const isChecked = (tw: TweakInfo) => overrides[tw.id] ?? !hasWarning(tw);
  const setChecked = (id: string, checked: boolean) => setOverrides((o) => ({ ...o, [id]: checked }));

  const selectedToggles = pending.filter(isChecked);
  const selectedActions = actions.filter(isChecked);
  const total = selectedToggles.length + selectedActions.length;
  const withConflicts = [...selectedToggles, ...selectedActions].filter((tw) => relevantConflicts(tw, true).length > 0);

  const apply = useMutation({
    mutationFn: async ({
      toggles,
      acts,
      createPoint,
    }: {
      toggles: TweakInfo[];
      acts: TweakInfo[];
      createPoint: boolean;
    }) =>
      withOperation("profile", async (reportProgress) => {
        if (createPoint) {
          reportProgress({ stageIndex: 1, stageTotal: 2, stage: "restorePoint" });
          setPhase("restore");
          try {
            await createRestorePoint(t("preview.restorePointDescription", { name: profile.name }), true);
          } catch (error) {
            if (error instanceof ProtectionOffError) throw error;
            throw new Error(t("preview.restorePointFailed", { error: errorMessage(error) }));
          }
        }
        setPhase("apply");
        const stage = { stageIndex: createPoint ? 2 : 1, stageTotal: createPoint ? 2 : 1 } as const;
        reportProgress({ ...stage, ...(createPoint ? { stage: "applyProfile" as const } : {}) });
        return api.applyTweaks(
          toggles.map((tw) => ({ id: tw.id, enabled: true })),
          acts.map((tw) => tw.id),
          (update) => reportProgress({ ...update, ...stage, stage: createPoint ? "applyProfile" : null }),
        );
      }),
    onSuccess: (result) => {
      setReport(result);
      // Ferramentas que acabaram de rodar ficam desmarcadas (não repetir sem querer); as outras escolhas ficam.
      setOverrides((o) => ({ ...o, ...Object.fromEntries(result.actionsRun.map((id) => [id, false])) }));
    },
    onError: (error) => {
      if (error instanceof ProtectionOffError) setProtectionOff(error.message);
      else toast.error(t("preview.applyFailed"), { description: errorMessage(error) });
    },
    onSettled: (_data, _error, { acts }) => {
      setPhase("idle");
      // Ferramentas mudam outras detecções (ex.: remover o OneDrive -> some dos programas e da inicialização).
      return acts.length > 0 ? invalidate("tweaks", "programs", "startup") : invalidate("tweaks");
    },
  });
  const busy = apply.isPending;

  const run = (createPoint = restorePoint) =>
    apply.mutate({ toggles: selectedToggles, acts: selectedActions, createPoint });
  const onApplyClick = () => {
    if (withConflicts.length > 0) setConfirmOpen(true);
    else run();
  };

  const nothingToDo = tweaks !== undefined && pending.length === 0 && actions.length === 0;

  return (
    <Sheet open={open} onOpenChange={(next) => (busy && !next ? undefined : onOpenChange(next))}>
      <SheetContent
        showCloseButton={false}
        className="gap-0 p-0 data-[side=right]:w-[min(500px,90vw)] data-[side=right]:sm:max-w-none"
        {...(profile.description ? {} : { "aria-describedby": undefined })}
      >
        <SheetHeader className="gap-1 border-b px-6 pt-6 pb-5">
          <SheetTitle className="text-lg font-semibold">{profile.name}</SheetTitle>
          {profile.description ? <SheetDescription>{profile.description}</SheetDescription> : null}
        </SheetHeader>

        <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto px-6 py-5">
          {report ? <ApplyResult report={report} /> : null}

          {isError && !tweaks ? (
            <Alert variant="destructive" className="gap-1.5">
              <AlertTitle>{t("preview.loadFailed")}</AlertTitle>
              <AlertDescription className="flex flex-col items-start gap-2">
                <p>{errorMessage(tweaksError)}</p>
                <Button variant="outline" onClick={() => void refetch()}>
                  {t("common:actions.retry")}
                </Button>
              </AlertDescription>
            </Alert>
          ) : null}

          {nothingToDo ? <p className="text-sm text-muted-foreground">{t("preview.nothingToDo")}</p> : null}

          {pending.length > 0 ? (
            <Section title={t("preview.pending.title")}>
              {pending.map((tw) => (
                <PreviewRow
                  key={tw.id}
                  tweak={tw}
                  checked={isChecked(tw)}
                  disabled={busy}
                  onCheckedChange={setChecked}
                  uncheckedLabel={t("preview.pending.unchecked")}
                />
              ))}
            </Section>
          ) : null}

          {actions.length > 0 ? (
            <Section title={t("preview.actions.title")}>
              {actions.map((tw) => (
                <PreviewRow
                  key={tw.id}
                  tweak={tw}
                  checked={isChecked(tw)}
                  disabled={busy}
                  onCheckedChange={setChecked}
                  uncheckedLabel={t("preview.actions.unchecked")}
                />
              ))}
            </Section>
          ) : null}

          {alreadyActive.length > 0 ? (
            <Section title={t("preview.alreadyActive.title")}>
              {alreadyActive.map((tw) => (
                <SettingsRow
                  key={tw.id}
                  muted
                  className="min-h-12 py-2.5"
                  title={tw.name}
                  description={tw.alreadyDone ?? undefined}
                />
              ))}
            </Section>
          ) : null}

          {locked.length > 0 ? (
            <Section title={t("preview.locked.title")}>
              {locked.map((tw) => (
                <SettingsRow
                  key={tw.id}
                  muted
                  className="min-h-12 py-2.5"
                  title={tw.name}
                  description={tw.locked ?? undefined}
                />
              ))}
            </Section>
          ) : null}

          {doneActions.length > 0 ? (
            <Section title={t("preview.doneActions.title")}>
              {doneActions.map((tw) => (
                <SettingsRow
                  key={tw.id}
                  muted
                  className="min-h-12 py-2.5"
                  title={tw.name}
                  description={tw.alreadyDone ?? undefined}
                />
              ))}
            </Section>
          ) : null}
        </div>

        <div className="flex flex-col gap-3 border-t px-6 py-4">
          <OperationProgress only={["profile"]} />
          <label className="flex cursor-pointer items-center gap-2.5 text-sm has-disabled:cursor-default">
            <Checkbox
              checked={restorePoint}
              disabled={busy}
              onCheckedChange={(checked) => setRestorePoint(checked === true)}
            />
            {t("preview.createRestorePoint")}
          </label>
          <div className="flex items-center justify-end gap-2">
            <Button variant="ghost" size="lg" disabled={busy} onClick={() => onOpenChange(false)}>
              {report ? t("common:actions.close") : t("common:actions.cancel")}
            </Button>
            <Button size="lg" disabled={busy || total === 0} onClick={onApplyClick}>
              {/* Sem rótulo próprio: o texto ao lado já diz a etapa (o padrão do shadcn, "Loading", é fixo em inglês). */}
              {busy ? <Spinner aria-hidden /> : null}
              {phase === "restore"
                ? t("preview.creatingRestorePoint")
                : busy
                  ? t("preview.applying")
                  : total === 0
                    ? t("preview.nothingSelected")
                    : t("preview.apply", { count: total })}
            </Button>
          </div>
        </div>

        <ConfirmDialog
          open={confirmOpen}
          onOpenChange={setConfirmOpen}
          className="sm:max-w-md!"
          title={t("preview.confirm.title")}
          descriptionClassName="flex flex-col gap-3"
          description={
            <div className="flex max-h-64 flex-col gap-3 overflow-y-auto rounded-lg bg-muted/50 p-3 text-[13px]">
              {withConflicts.map((tw) => (
                <div key={tw.id} className="flex flex-col gap-1.5">
                  <p className="font-medium text-foreground">{tw.name}</p>
                  <ConflictList conflicts={relevantConflicts(tw, true)} />
                </div>
              ))}
            </div>
          }
          confirmLabel={t("preview.confirm.proceed")}
          onConfirm={() => run()}
        />

        <ProtectionOffDialog
          open={protectionOff !== null}
          onOpenChange={(o) => (o ? undefined : setProtectionOff(null))}
          message={protectionOff ?? ""}
          continueLabel={t("preview.applyWithoutPoint")}
          onContinue={() => run(false)}
        />
      </SheetContent>
    </Sheet>
  );
}

function PreviewRow({
  tweak,
  checked,
  disabled,
  onCheckedChange,
  uncheckedLabel,
}: {
  tweak: TweakInfo;
  checked: boolean;
  disabled: boolean;
  onCheckedChange: (id: string, checked: boolean) => void;
  uncheckedLabel: string;
}) {
  const { t } = useTranslation("profiles");
  const id = `profile-item-${tweak.id}`;
  const conflicts = relevantConflicts(tweak, true);
  const warning = hasWarning(tweak);
  const hasExtra = tweak.requiresRestart || conflicts.length > 0;
  return (
    <SettingsRow
      clickable
      htmlFor={id}
      leading={
        <Checkbox
          id={id}
          checked={checked}
          disabled={disabled}
          onCheckedChange={(c) => onCheckedChange(tweak.id, c === true)}
        />
      }
      title={tweak.name}
      description={tweak.description}
      meta={checked ? undefined : <span className="text-xs">{uncheckedLabel}</span>}
      extra={
        hasExtra ? (
          <>
            {tweak.requiresRestart ? (
              <span className="text-muted-foreground">{t("preview.row.requiresRestart")}</span>
            ) : null}
            {conflicts.map((c, i) =>
              c.severity === "warning" ? (
                <StatusMessage key={`${c.program}-${i}`} tone="warning" className="basis-full">
                  {t("preview.row.mayAffect", { program: c.program, message: c.message })}
                </StatusMessage>
              ) : (
                <span key={`${c.program}-${i}`} className="basis-full text-muted-foreground">
                  {t("preview.row.mayAffect", { program: c.program, message: c.message })}
                </span>
              ),
            )}
            {warning && !checked ? (
              <span className="basis-full text-muted-foreground">{t("preview.row.uncheckedByDefault")}</span>
            ) : null}
          </>
        ) : undefined
      }
    />
  );
}

function ApplyResult({ report }: { report: ApplyReport }) {
  const { t } = useTranslation("profiles");
  const tweaks = t("preview.result.tweaks", { count: report.applied.length });
  const summary =
    report.actionsRun.length > 0
      ? t("preview.result.summaryWithTools", {
          tweaks,
          tools: t("preview.result.tools", { count: report.actionsRun.length }),
        })
      : t("preview.result.summary", { tweaks });
  return (
    <Alert className="gap-1.5 border-0 bg-muted/40 px-4 py-3">
      <AlertTitle>
        {report.failed.length === 0 ? t("preview.result.title") : t("preview.result.titlePartial")}
      </AlertTitle>
      <AlertDescription className="flex flex-col gap-2 [&_p:not(:last-child)]:mb-0">
        <p>{summary}</p>
        {report.failed.length > 0 ? (
          <ul className="flex flex-col gap-1">
            {report.failed.map((f) => (
              <li key={f.id}>
                <span className="font-medium text-destructive">{f.name}</span> — {f.error}
              </li>
            ))}
          </ul>
        ) : null}
        {report.restartRequired ? (
          <StatusMessage tone="warning">{t("preview.result.restartRequired")}</StatusMessage>
        ) : null}
      </AlertDescription>
    </Alert>
  );
}
