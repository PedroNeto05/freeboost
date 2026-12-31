import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Progress } from "@/components/ui/progress";
import { cn } from "@/lib/utils";

interface StatProps {
  /** Rótulo curto acima do número ("Processador"). */
  label: ReactNode;
  /** O número em destaque ("42%", "12,3 GB"). */
  value: ReactNode;
  /** Linha discreta abaixo ("8 núcleos · 16 threads"). */
  hint?: ReactNode;
  /** Pinta o número de verde (só para o número mais importante da tela). */
  accent?: boolean;
  /** Conteúdo extra sob o número (ex.: <UsageBar />). */
  children?: ReactNode;
  className?: string;
}

/** Número em destaque com rótulo. Coloque vários dentro de <StatGrid>. */
export function Stat({ label, value, hint, accent, children, className }: StatProps) {
  return (
    <div className={cn("flex min-w-0 flex-col gap-1 px-5 py-4", className)}>
      <span className="text-sm text-muted-foreground">{label}</span>
      <span className={cn("truncate text-2xl font-semibold tracking-tight tabular-nums", accent && "text-primary")}>
        {value}
      </span>
      {children ? <div className="mt-1.5">{children}</div> : null}
      {hint ? <span className="text-xs text-muted-foreground tabular-nums">{hint}</span> : null}
    </div>
  );
}

/** Faixa de números lado a lado num único contêiner, separados por divisórias verticais. */
export function StatGrid({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div
      className={cn("grid auto-cols-fr grid-flow-col divide-x overflow-hidden rounded-lg border bg-card", className)}
    >
      {children}
    </div>
  );
}

/**
 * Barra de uso fina que fica âmbar acima de 75% e vermelha acima de 90%.
 * Sem valor (ainda medindo), fica vazia e indeterminada: o leitor de tela ouve "Calculando", não "0%".
 */
export function UsageBar({ value, className }: { value: number | null | undefined; className?: string }) {
  const { t } = useTranslation();
  const known = value != null;
  const v = value ?? 0;
  return (
    <Progress
      value={known ? v : null}
      aria-label={known ? `${Math.round(v)}%` : t("status.measuring")}
      className={cn(
        "h-1",
        v >= 90
          ? "*:data-[slot=progress-indicator]:bg-destructive"
          : v >= 75 && "*:data-[slot=progress-indicator]:bg-warning",
        className,
      )}
    />
  );
}
