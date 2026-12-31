import type { ComponentProps } from "react";
import { CircleAlert, CircleCheck, Lock, TriangleAlert } from "lucide-react";
import { cn } from "@/lib/utils";

const TONES = {
  success: { icon: CircleCheck, color: "size-4 text-success" },
  warning: { icon: TriangleAlert, color: "size-4 text-warning" },
  error: { icon: CircleAlert, color: "size-4 text-destructive" },
  locked: { icon: Lock, color: "size-4 text-warning" },
};

interface StatusMessageProps extends ComponentProps<"div"> {
  tone: keyof typeof TONES;
}

/** Mensagem de estado ou resultado: 14px na cor normal do texto; só o ícone leva a cor. */
export function StatusMessage({ tone, className, children, ...props }: StatusMessageProps) {
  const { icon: Icon, color } = TONES[tone];
  return (
    <div
      data-slot="status-message"
      className={cn("relative block min-w-0 pl-6 text-sm font-normal break-words text-foreground", className)}
      {...props}
    >
      <Icon aria-hidden="true" className={cn("absolute top-0.5 left-0", color)} />
      {children}
    </div>
  );
}
