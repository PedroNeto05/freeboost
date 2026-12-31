import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

interface SectionProps {
  /** Título curto da seção (normal, sem caixa alta). */
  title?: ReactNode;
  /** Ao lado do título (ex.: botão de informações). */
  titleAddon?: ReactNode;
  /** Frase opcional sob o título. */
  description?: ReactNode;
  /** Conteúdo à direita do título (ex.: botão pequeno, contador). */
  actions?: ReactNode;
  /**
   * true (padrão): envolve os filhos num contêiner agrupado (SettingsGroup) — linhas separadas por divisórias.
   * false: filhos livres (grade de números, texto, etc.).
   */
  grouped?: boolean;
  children: ReactNode;
  className?: string;
}

/** Bloco de uma tela: título pequeno + lista agrupada (estilo Configurações do Windows 11). */
export function Section({
  title,
  titleAddon,
  description,
  actions,
  grouped = true,
  children,
  className,
}: SectionProps) {
  return (
    <section className={cn("flex flex-col gap-3", className)}>
      {title || actions ? (
        <div className="flex items-center justify-between gap-4 px-1">
          <div className="min-w-0">
            {title ? (
              titleAddon ? (
                <div className="flex items-center gap-1.5">
                  <h2 className="text-sm font-medium text-foreground">{title}</h2>
                  {titleAddon}
                </div>
              ) : (
                <h2 className="text-sm font-medium text-foreground">{title}</h2>
              )
            ) : null}
            {description ? <p className="mt-0.5 text-sm text-muted-foreground">{description}</p> : null}
          </div>
          {actions ? <div className="flex shrink-0 items-center gap-2">{actions}</div> : null}
        </div>
      ) : null}
      {grouped ? <SettingsGroup>{children}</SettingsGroup> : children}
    </section>
  );
}

/** Contêiner com borda e cantos arredondados; filhos diretos ganham divisórias finas entre si. */
export function SettingsGroup({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div className={cn("flex flex-col divide-y overflow-hidden rounded-lg border bg-card", className)}>{children}</div>
  );
}
