import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Menu, Minus, Square, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { useSidebar } from "@/components/ui/sidebar";
import { subscribeWhileMounted } from "@/lib/tauri-events";
import { cn } from "@/lib/utils";
import { SidebarOperationProgress } from "./sidebar-operation-progress";

/** Executa uma operação na janela atual; fora do Tauri (vite no navegador) não faz nada. */
function withWindow(fn: (win: ReturnType<typeof getCurrentWindow>) => Promise<unknown>) {
  if (!isTauri()) return;
  fn(getCurrentWindow()).catch((error) => console.warn("Falha na janela:", error));
}

function WindowButton({
  label,
  onClick,
  className,
  expanded,
  children,
}: {
  label: string;
  onClick: () => void;
  /** Só para o botão que abre o menu (aria-expanded). */
  expanded?: boolean;
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <Button
      variant="ghost"
      aria-label={label}
      title={label}
      aria-expanded={expanded}
      aria-haspopup={expanded === undefined ? undefined : "dialog"}
      onClick={onClick}
      className={cn(
        "h-full w-11 rounded-none border-0 text-muted-foreground hover:bg-accent focus-visible:ring-inset active:not-aria-[haspopup]:translate-y-0 [&_svg:not([class*='size-'])]:size-3.5",
        className,
      )}
    >
      {children}
    </Button>
  );
}

/**
 * Barra de título customizada sem depender do SidebarProvider (usada também na tela de bloqueio).
 * Arrastar / duplo clique via data-tauri-drag-region.
 */
export function WindowTitleBar({ left }: { left?: React.ReactNode }) {
  const { t } = useTranslation("layout");
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    const win = getCurrentWindow();
    const sync = () => win.isMaximized().then(setMaximized, () => {});
    sync();
    return subscribeWhileMounted(() => win.onResized(sync));
  }, []);

  return (
    <header data-tauri-drag-region className="flex h-10 shrink-0 items-center justify-between select-none">
      <div className="flex h-full min-w-0 items-center">{left}</div>
      <div className="flex h-full shrink-0">
        <WindowButton label={t("titleBar.minimize")} onClick={() => withWindow((w) => w.minimize())}>
          <Minus />
        </WindowButton>
        <WindowButton
          label={maximized ? t("titleBar.restore") : t("titleBar.maximize")}
          onClick={() => withWindow((w) => w.toggleMaximize())}
        >
          {maximized ? <Copy className="-scale-x-100" /> : <Square />}
        </WindowButton>
        <WindowButton
          label={t("titleBar.close")}
          onClick={() => withWindow((w) => w.close())}
          className="hover:bg-destructive hover:text-destructive-foreground focus-visible:bg-destructive focus-visible:text-destructive-foreground focus-visible:ring-destructive-foreground dark:hover:bg-destructive"
        >
          <X className="size-4!" />
        </WindowButton>
      </div>
    </header>
  );
}

/**
 * Barra de título do app com o menu lateral: o nome do app só aparece com o menu recolhido ou escondido;
 * na janela estreita, o botão à esquerda abre o menu por cima do conteúdo.
 */
export function TitleBar() {
  const { t } = useTranslation("layout");
  const { state, isMobile, openMobile, setOpenMobile } = useSidebar();

  return (
    <WindowTitleBar
      left={
        <>
          {isMobile ? (
            <WindowButton
              label={t("sidebar.openMenu")}
              onClick={() => setOpenMobile(true)}
              expanded={openMobile}
              className="text-foreground [&_svg:not([class*='size-'])]:size-4"
            >
              <Menu />
            </WindowButton>
          ) : null}
          <span
            className={cn("pointer-events-none truncate text-xs text-muted-foreground", isMobile ? "pl-2" : "pl-4")}
          >
            {isMobile || state === "collapsed" ? "FreeBoost" : null}
          </span>
          {isMobile && !openMobile ? <SidebarOperationProgress titleBar /> : null}
        </>
      }
    />
  );
}
