import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { cn } from "@/lib/utils";

interface NoteProps {
  /** Ícone pequeno opcional (só quando acrescenta sentido). */
  icon?: LucideIcon;
  /** default = neutro · warning = atenção (texto/ícone âmbar, fundo neutro). */
  tone?: "default" | "warning";
  /** Botão/link à direita. */
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}

/** Aviso calmo de uma ou duas linhas (ex.: nota de anti-cheat, requisito de administrador). */
export function Note({ icon: Icon, tone = "default", action, children, className }: NoteProps) {
  return (
    <Alert
      role={tone === "warning" ? "alert" : "note"}
      className={cn(
        "flex items-center gap-3 border-0 bg-muted/40 px-4 py-2.5",
        tone === "warning" && "bg-warning/[0.07]",
        className,
      )}
    >
      {Icon ? (
        <Icon className={cn("size-4 shrink-0", tone === "warning" ? "size-4 text-warning" : "text-muted-foreground")} />
      ) : null}
      <AlertDescription className="min-w-0 flex-1 text-pretty text-muted-foreground">{children}</AlertDescription>
      {action ? <div className="shrink-0">{action}</div> : null}
    </Alert>
  );
}
