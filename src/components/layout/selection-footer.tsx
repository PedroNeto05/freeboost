import type { ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";

/** Rodapé fixo de uma tela com seleção: o resumo do que está marcado e a ação. */
export function SelectionFooter({
  children,
  label,
  busy,
  busyText,
  spinnerLabel = busyText,
  disabled,
  variant,
  className,
  onClick,
}: {
  children: ReactNode;
  label: string;
  busy: boolean;
  busyText: string;
  spinnerLabel?: string;
  disabled: boolean;
  variant?: "destructive";
  className?: string;
  onClick: () => void;
}) {
  return (
    <>
      <p className="text-sm text-muted-foreground">{children}</p>
      <Button size="lg" variant={variant} className={className} disabled={disabled} onClick={onClick}>
        {busy ? <Spinner aria-label={spinnerLabel} /> : null}
        {busy ? busyText : label}
      </Button>
    </>
  );
}
