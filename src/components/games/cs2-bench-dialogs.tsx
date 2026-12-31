import { useEffect, useRef, useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { toast } from "@/lib/toast";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { useDiscardBench, useRestartNow } from "@/components/games/cs2-bench-actions";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { api } from "@/lib/api";
import { estimateMinutes, formatDelta, fullBenchPartialText, fullBenchSummary } from "@/lib/cs2bench";
import i18n from "@/lib/i18n";
import { invalidate, queries, queryClient, REPAIR_RUN_MUTATION_KEY, useRepairRunning } from "@/lib/queries";
import { subscribeWhileMounted } from "@/lib/tauri-events";
import { CS2BENCH_RESUME_REQUESTED_EVENT } from "@/lib/types";
import { useCs2BenchNotices } from "@/stores/cs2-bench-notice";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { useCs2FullBench } from "@/stores/cs2-full-bench";
import { useNavigation } from "@/stores/navigation";

interface StartWarningDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Quantas vezes o CS2 vai abrir. */
  runs: number;
  /** Pode pedir para reiniciar o PC no meio. */
  mayRestart: boolean;
  /** O que vai mudar, opções (ponto de restauração)... */
  children?: ReactNode;
  confirmLabel: string;
  onConfirm: () => void;
}

/** Aviso antes de começar: o app abre e fecha o CS2 sozinho; não tocar no PC até o fim. */
export function StartWarningDialog({
  open,
  onOpenChange,
  runs,
  mayRestart,
  children,
  confirmLabel,
  onConfirm,
}: StartWarningDialogProps) {
  const { t } = useTranslation("cs2bench");
  const [min, max] = estimateMinutes(runs);
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={onOpenChange}
      className="sm:max-w-md!"
      title={t("warning.title")}
      descriptionClassName="flex flex-col gap-3"
      description={
        <>
          <p>{t("warning.body", { count: runs, min, max })}</p>
          <p>{t("warning.localOnly")}</p>
          {mayRestart ? <p>{t("warning.mayRestart")}</p> : null}
          {children}
        </>
      }
      confirmLabel={confirmLabel}
      onConfirm={onConfirm}
    />
  );
}

/** Depois de aplicar um perfil que pede reinício: reiniciar agora ou depois. */
function RestartDialog({ blocked }: { blocked: boolean }) {
  const { t } = useTranslation(["cs2bench", "repair"]);
  const repairRunning = useRepairRunning();
  const phase = useCs2BenchStore((s) => s.phase);
  const outcome = useCs2BenchStore((s) => s.outcome);
  const dismiss = useCs2BenchStore((s) => s.dismiss);
  const restart = useRestartNow();
  const busy = restart.isPending || restart.isSuccess;

  return (
    <AlertDialog
      open={!blocked && phase === "awaitingRestart"}
      onOpenChange={(open) => (!open && !busy ? dismiss() : undefined)}
    >
      <AlertDialogContent className="sm:max-w-md!">
        <AlertDialogHeader>
          <AlertDialogTitle>{t("restart.title")}</AlertDialogTitle>
          <AlertDialogDescription asChild>
            <div className="flex flex-col gap-3">
              <p>{t("restart.applied")}</p>
              <p>
                {outcome?.autoResume ? t("restart.autoResume") : t("restart.manualResume")} {t("restart.steamHint")}
              </p>
              {repairRunning ? <p>{t("repair:result.restartBlocked")}</p> : null}
            </div>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel disabled={busy}>{t("restart.later")}</AlertDialogCancel>
          <AlertDialogAction
            disabled={busy || repairRunning}
            onClick={(e) => {
              e.preventDefault();
              restart.mutate();
            }}
          >
            {t("pending.restartNow")}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/**
 * Fechar a janela no meio do teste: confirma antes (o teste é cancelado, o CS2 fechado e o fps_max
 * restaurado) e só fecha depois que o cancelamento termina. Protege também reparos nativos em andamento.
 */
export function Cs2CloseGuard({ children }: { children?: (open: boolean) => ReactNode }) {
  const { t } = useTranslation("cs2bench");
  const [open, setOpen] = useState(false);
  const [closing, setClosing] = useState(false);
  const [full, setFull] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    return subscribeWhileMounted(() =>
      getCurrentWindow().onCloseRequested(async (event) => {
        const preventCloseForRepair = () => {
          if (queryClient.isMutating({ mutationKey: REPAIR_RUN_MUTATION_KEY }) === 0) return false;
          event.preventDefault();
          toast.info(i18n.t("repair:result.closeBlocked"), { id: "repair-close-blocked", persistent: true });
          return true;
        };
        if (preventCloseForRepair()) return;
        if (useCs2FullBench.getState().running) {
          event.preventDefault();
          setFull(true);
          setOpen(true);
          return;
        }
        const store = useCs2BenchStore.getState();
        // A tela pode não saber que o teste roda (webview recarregado): pergunta ao backend.
        if (store.phase !== "running") {
          const running = await api.cs2benchRunning().catch(() => false);
          if (preventCloseForRepair()) return;
          if (!running) return;
          void store.attach();
        }
        event.preventDefault();
        setFull(false);
        setOpen(true);
      }),
    );
  }, []);

  const confirm = async () => {
    setClosing(true);
    const close = () =>
      void getCurrentWindow()
        .destroy()
        .catch(() => setClosing(false));
    if (full) {
      await useCs2FullBench.getState().cancelAndWait();
      return close();
    }
    const store = useCs2BenchStore;
    if (store.getState().phase !== "running") {
      // Reconectando (ou a tela não acompanhava): cancela pelo backend e espera ele parar.
      if (!(await api.cs2benchRunning().catch(() => false))) return close();
      await store.getState().attach();
      if (store.getState().phase !== "running") return close();
    }
    const unsubscribe = store.subscribe((s) => {
      if (s.phase === "running") return;
      unsubscribe();
      close();
    });
    store.getState().cancel();
  };

  return (
    <>
      {children?.(open)}
      <AlertDialog open={open} onOpenChange={(o) => (closing ? undefined : setOpen(o))}>
        <AlertDialogContent className="sm:max-w-md!">
          <AlertDialogHeader>
            <AlertDialogTitle>{t("close.title")}</AlertDialogTitle>
            <AlertDialogDescription>
              {t(full ? (closing ? "full.closing" : "full.closeBody") : closing ? "close.closing" : "close.body")}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={closing}>{t("close.keepTesting")}</AlertDialogCancel>
            <AlertDialogAction
              disabled={closing}
              onClick={(e) => {
                e.preventDefault();
                void confirm();
              }}
            >
              {t("close.confirm")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}

/**
 * Na abertura do app: benchmark pendente (aberto pela tarefa de retomada ou manualmente) ->
 * "Continuar ou cancelar?" e, ao continuar, o aviso de não tocar no PC. Fica no App (vale em qualquer tela).
 * Também reconecta ao progresso se a tela recarregou com o teste rodando.
 */
export function Cs2ResumeDialog({ blocked = false }: { blocked?: boolean }) {
  const { t } = useTranslation(["cs2bench", "common", "repair"]);
  const repairRunning = useRepairRunning();
  const { data: status } = useQuery(queries.cs2bench);
  const phase = useCs2BenchStore((s) => s.phase);
  const resume = useCs2BenchStore((s) => s.resume);
  const attach = useCs2BenchStore((s) => s.attach);
  const setPage = useNavigation((s) => s.setPage);
  const setCs2Tab = useNavigation((s) => s.setCs2Tab);
  // Pergunta uma vez por abertura do app (depois a tela do CS2 mostra o pendente).
  const [handled, setHandled] = useState(false);
  const [step, setStep] = useState<"ask" | "warn">("ask");
  const restartNow = useRestartNow();
  const discard = useDiscardBench(() => setHandled(true));
  const busy = restartNow.isPending || restartNow.isSuccess || discard.isPending;
  const attached = useRef(false);

  // Webview recarregado no meio do teste: o backend roda e esta tela não sabe. Volta a acompanhar.
  useEffect(() => {
    if (!blocked && status?.running && phase === "idle" && !attached.current) {
      attached.current = true;
      void attach();
    }
  }, [blocked, status?.running, phase, attach]);

  // A tarefa de retomada disparou com o app já aberto (single-instance repassou): pergunta de novo.
  useEffect(() => {
    if (!isTauri()) return;
    return subscribeWhileMounted(() =>
      listen(CS2BENCH_RESUME_REQUESTED_EVENT, () => {
        setStep("ask");
        setHandled(false);
        void invalidate("cs2bench");
      }),
    );
  }, []);

  const pending = status?.pending ?? null;
  // Esperando um reinício que ainda não aconteceu: a tela do CS2 oferece "Reiniciar agora".
  const waitingRestart = pending?.stage === "awaitingRestart" && !pending.restartDone;
  const canPrompt = !blocked && !handled && phase === "idle" && !status?.running;
  const open = canPrompt && pending !== null && !waitingRestart;
  // Aberto pela tarefa sem reinício de verdade (desligou/ligou, trocou de usuário): avisa uma vez.
  const notRestartedOpen = canPrompt && waitingRestart && status?.openedWithoutRestart === true;
  const interrupted = pending?.stage === "before" || pending?.stage === "applying";

  const start = () => {
    setHandled(true);
    // O progresso fica na aba de vídeo, mesmo que o usuário tenha deixado outra aberta.
    setCs2Tab("video");
    setPage("cs2");
    void resume();
  };

  if (!pending) return null;

  if (waitingRestart) {
    return (
      <AlertDialog open={notRestartedOpen} onOpenChange={(o) => (o || busy ? undefined : setHandled(true))}>
        <AlertDialogContent className="sm:max-w-md!">
          <AlertDialogHeader>
            <AlertDialogTitle>{t("resume.notRestartedTitle")}</AlertDialogTitle>
            <AlertDialogDescription asChild>
              <div className="space-y-2">
                <p>{t("resume.notRestartedBody", { profile: pending.profileName })}</p>
                {repairRunning ? <p>{t("repair:result.restartBlocked")}</p> : null}
              </div>
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy}>{t("restart.later")}</AlertDialogCancel>
            <AlertDialogAction
              disabled={busy || repairRunning}
              onClick={(e) => {
                e.preventDefault();
                restartNow.mutate();
              }}
            >
              {t("pending.restartNow")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    );
  }

  if (step === "warn") {
    return (
      <StartWarningDialog
        open={open}
        onOpenChange={(o) => (o ? undefined : setHandled(true))}
        runs={status?.rounds ?? 2}
        mayRestart={false}
        confirmLabel={t("start.resumeConfirm")}
        onConfirm={start}
      >
        <p>{t("resume.warmup")}</p>
      </StartWarningDialog>
    );
  }

  return (
    <AlertDialog open={open} onOpenChange={(o) => (o || busy ? undefined : setHandled(true))}>
      <AlertDialogContent className="sm:max-w-md!">
        <AlertDialogHeader>
          <AlertDialogTitle>
            {interrupted ? t("resume.interruptedTitle") : t("resume.askTitle", { profile: pending.profileName })}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {pending.stage === "applying"
              ? t("resume.applyingBody")
              : interrupted
                ? t("resume.interruptedBody")
                : t("resume.appliedBody")}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          {interrupted ? (
            <AlertDialogAction
              disabled={busy}
              onClick={(e) => {
                e.preventDefault();
                discard.mutate();
              }}
            >
              {t("resume.gotIt")}
            </AlertDialogAction>
          ) : (
            <>
              <AlertDialogCancel
                disabled={busy}
                onClick={(e) => {
                  e.preventDefault();
                  discard.mutate();
                }}
              >
                {t("pending.cancelBench")}
              </AlertDialogCancel>
              <AlertDialogAction
                disabled={busy}
                onClick={(e) => {
                  e.preventDefault();
                  setStep("warn");
                }}
              >
                {t("common:actions.continue")}
              </AlertDialogAction>
            </>
          )}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

export function Cs2BenchCompletionDialog({ blocked = false }: { blocked?: boolean }) {
  const { t } = useTranslation("cs2bench");
  const { t: common } = useTranslation("common");
  const notice = useCs2BenchNotices((s) => s.notices[0]);
  const acknowledge = useCs2BenchNotices((s) => s.acknowledge);
  let title = t("completion.title");
  let description: string | null = null;
  if (notice?.kind === "current") {
    const { avgDeltaPct, p1DeltaPct } = notice.result;
    description = `${t("result.avgFps")} ${formatDelta(avgDeltaPct)} · ${t("result.p1")} ${formatDelta(p1DeltaPct)}`;
  } else if (notice?.kind === "full") {
    const { report, reason } = notice;
    if (report.partial) {
      title = t("completion.partialTitle");
      description = [fullBenchPartialText(t, report), reason].filter(Boolean).join(" ");
    } else {
      description = fullBenchSummary(t, report) ?? t(`full.verdict.${report.conclusion}.title`);
    }
  } else if (notice?.kind === "error") {
    title = t("toast.stopped");
    description = notice.reason;
  }

  return (
    <AlertDialog open={!blocked && notice !== undefined}>
      <AlertDialogContent className="sm:max-w-md!" onEscapeKeyDown={(event) => event.preventDefault()}>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel variant="default" onClick={acknowledge}>
            {common("actions.close")}
          </AlertDialogCancel>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

export function Cs2BenchDialogs() {
  const hasNotice = useCs2BenchNotices((s) => s.notices.length > 0);
  const fullRunning = useCs2FullBench((s) => s.running);
  return (
    <Cs2CloseGuard>
      {(closeOpen) => {
        const blocked = closeOpen || hasNotice || fullRunning;
        return (
          <>
            <Cs2ResumeDialog blocked={blocked} />
            <RestartDialog blocked={blocked} />
            <Cs2BenchCompletionDialog blocked={closeOpen} />
          </>
        );
      }}
    </Cs2CloseGuard>
  );
}
