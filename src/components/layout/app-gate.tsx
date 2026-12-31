import { useEffect, useRef, useState, type RefObject } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { RefreshCw, ShieldAlert } from "lucide-react";
import { AlertDialog as AlertDialogPrimitive } from "radix-ui";
import { useTranslation } from "react-i18next";
import App from "@/App";
import { WindowTitleBar } from "@/components/layout/title-bar";
import { AlertDialog, AlertDialogDescription, AlertDialogPortal, AlertDialogTitle } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { currentLanguage } from "@/lib/i18n";
import { syncBackendLocale } from "@/lib/language";
import { prefetchAll } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { subscribeWhileMounted } from "@/lib/tauri-events";
import { ANTICHEAT_BLOCKED_EVENT, type AntiCheatGate } from "@/lib/types";
import { CLEAR_GATE, isGateBlocked, readInitialAntiCheatGate, useAntiCheatGate } from "@/stores/anticheat-gate";

type CheckStatus = "stillOpen" | "failed" | null;

/**
 * Sincroniza o idioma do backend, lê o bloqueio de FACEIT/Gamers Club e só pré-carrega as telas
 * quando está liberado. Fora do Tauri ou em falha de leitura, segue como liberado.
 */
export async function bootWithAntiCheatGate(): Promise<AntiCheatGate> {
  await syncBackendLocale(currentLanguage());
  const gate = await readInitialAntiCheatGate();
  if (!isGateBlocked(gate)) prefetchAll();
  return gate;
}

function useBlockedNames(gate: AntiCheatGate): string {
  const { t } = useTranslation("layout");
  if (gate.faceit && gate.gamersClub) {
    return t("antiCheatGate.bothNames", { first: "FACEIT", second: "Gamers Club" });
  }
  if (gate.faceit) return "FACEIT";
  if (gate.gamersClub) return "Gamers Club";
  return "";
}

function AntiCheatBlockScreen({
  gate,
  checking,
  status,
  buttonRef,
  onCheckAgain,
}: {
  gate: AntiCheatGate;
  checking: boolean;
  status: CheckStatus;
  buttonRef: RefObject<HTMLButtonElement | null>;
  onCheckAgain: () => void;
}) {
  const { t } = useTranslation("layout");
  const names = useBlockedNames(gate);
  const statusText =
    status === "stillOpen"
      ? t("antiCheatGate.stillOpen", { names })
      : status === "failed"
        ? t("antiCheatGate.checkFailed")
        : null;

  return (
    <main className="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-6">
      <Empty className="max-w-md flex-none border-0 p-0">
        <EmptyHeader>
          <EmptyMedia
            variant="icon"
            className="size-10 bg-warning/10 text-warning [&_svg:not([class*='size-'])]:size-5"
          >
            <ShieldAlert />
          </EmptyMedia>
          <EmptyTitle className="text-base font-semibold">
            <AlertDialogTitle asChild>
              <h1>{t("antiCheatGate.title", { names })}</h1>
            </AlertDialogTitle>
          </EmptyTitle>
          <EmptyDescription>
            <AlertDialogDescription>{t("antiCheatGate.description")}</AlertDialogDescription>
          </EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          <Button ref={buttonRef} disabled={checking} onClick={onCheckAgain}>
            {checking ? <Spinner /> : <RefreshCw />}
            {t("antiCheatGate.checkAgain")}
          </Button>
          {statusText ? (
            <p role="status" className="text-xs text-muted-foreground">
              {statusText}
            </p>
          ) : null}
        </EmptyContent>
      </Empty>
    </main>
  );
}

/**
 * Envolve o `App` com a proteção de abertura e execução:
 * - bloqueado na abertura: só barra de título + tela de bloqueio (`App` não monta e nada é pré-carregado);
 * - bloqueado depois (evento do backend): a tela cobre o app inteiro mantendo `App` montado, inerte e
 *   oculto para tecnologias assistivas, preservando estado e restaurando o foco ao liberar.
 * A tela é um diálogo modal: fica por cima de qualquer diálogo que já estava aberto, sem perder o clique.
 */
export function AppGate() {
  const gate = useAntiCheatGate((s) => s.gate);
  const setGate = useAntiCheatGate((s) => s.setGate);
  const blocked = isGateBlocked(gate);
  const [appMounted, setAppMounted] = useState(!blocked);
  const [checking, setChecking] = useState(false);
  const [status, setStatus] = useState<CheckStatus>(null);
  const checkButtonRef = useRef<HTMLButtonElement>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasBlockedRef = useRef(blocked);

  useEffect(() => {
    if (!isTauri()) return;
    return subscribeWhileMounted(() =>
      listen<AntiCheatGate>(ANTICHEAT_BLOCKED_EVENT, (event) => {
        if (!isGateBlocked(event.payload)) return;
        if (!isGateBlocked(useAntiCheatGate.getState().gate) && document.activeElement instanceof HTMLElement) {
          previousFocusRef.current = document.activeElement;
        }
        setStatus(null);
        setGate(event.payload);
      }),
    );
  }, [setGate]);

  useEffect(() => {
    const wasBlocked = wasBlockedRef.current;
    wasBlockedRef.current = blocked;
    if (!blocked && wasBlocked) {
      const previous = previousFocusRef.current;
      previousFocusRef.current = null;
      if (previous?.isConnected) {
        previous.focus();
      }
    }
  }, [blocked]);

  useEffect(() => {
    if (blocked && !checking && status !== null) {
      checkButtonRef.current?.focus();
    }
  }, [blocked, checking, status]);

  const handleCheckAgain = async () => {
    if (checking) return;
    setChecking(true);
    try {
      const next = isTauri() ? await api.anticheatGate() : CLEAR_GATE;
      setGate(next);
      if (isGateBlocked(next)) {
        setStatus("stillOpen");
      } else {
        setStatus(null);
        if (!appMounted) {
          prefetchAll();
          setAppMounted(true);
        }
      }
    } catch {
      setStatus("failed");
    } finally {
      setChecking(false);
    }
  };

  return (
    <>
      {appMounted ? (
        <div
          className={cn("h-svh overflow-hidden", blocked && "invisible")}
          aria-hidden={blocked || undefined}
          inert={blocked || undefined}
        >
          <App />
        </div>
      ) : null}
      <AlertDialog open={blocked}>
        <AlertDialogPortal>
          <AlertDialogPrimitive.Content
            className="fixed inset-0 z-[100] flex flex-col overflow-hidden bg-background outline-none"
            onOpenAutoFocus={(event) => {
              event.preventDefault();
              checkButtonRef.current?.focus();
            }}
          >
            <WindowTitleBar
              left={<span className="pointer-events-none truncate pl-4 text-xs text-muted-foreground">FreeBoost</span>}
            />
            <AntiCheatBlockScreen
              gate={gate}
              checking={checking}
              status={status}
              buttonRef={checkButtonRef}
              onCheckAgain={() => void handleCheckAgain()}
            />
          </AlertDialogPrimitive.Content>
        </AlertDialogPortal>
      </AlertDialog>
    </>
  );
}
