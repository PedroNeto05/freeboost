import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** Largura e respiro horizontais da coluna de conteúdo (usado também pela faixa de admin). */
export const CONTENT_COLUMN = "mx-auto w-full max-w-[920px] px-8";

interface PageShellProps {
  /** Título da tela (texto simples, sem ícone). */
  title: string;
  /** Uma frase dizendo para que serve a tela. */
  description?: ReactNode;
  /** Botões à direita do título (ex.: "Reanalisar", busca). */
  actions?: ReactNode;
  /** Barra fixa no rodapé da janela (ex.: total selecionado + botão principal). */
  footer?: ReactNode;
  children: ReactNode;
  className?: string;
  fillHeight?: boolean;
}

/**
 * Estrutura padrão de uma tela: coluna centralizada com título + subtítulo e,
 * opcionalmente, uma barra de ação fixa no rodapé.
 */
export function PageShell({ title, description, actions, footer, children, className, fillHeight }: PageShellProps) {
  return (
    <div className={cn("flex flex-col", fillHeight ? "h-full" : "min-h-full")}>
      <div className={cn(CONTENT_COLUMN, "flex flex-1 flex-col gap-8 pt-7 pb-10", className)}>
        <header className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
          <div className="min-w-0 flex-1 basis-80">
            <h1 className="text-2xl font-semibold tracking-tight">{title}</h1>
            {description ? <p className="mt-1 text-sm text-muted-foreground">{description}</p> : null}
          </div>
          {actions ? <div className="flex shrink-0 items-center gap-2">{actions}</div> : null}
        </header>
        {children}
      </div>
      {footer ? (
        <div className="sticky bottom-0 z-10 border-t bg-background/90 backdrop-blur-sm">
          <div className={cn(CONTENT_COLUMN, "flex min-h-14 items-center justify-between gap-4 py-2.5")}>{footer}</div>
        </div>
      ) : null}
    </div>
  );
}
