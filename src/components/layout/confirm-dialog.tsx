import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";

interface ConfirmDialogProps {
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  /** Botão que abre o diálogo, no lugar de `open`. */
  trigger?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  /** Descrição em blocos: vira um `div` com estas classes. */
  descriptionClassName?: string;
  /** Entre o cabeçalho e os botões. */
  children?: ReactNode;
  confirmLabel: ReactNode;
  cancelLabel?: ReactNode;
  variant?: "default" | "destructive";
  /** Desativa só a ação de confirmar. */
  disabled?: boolean;
  onConfirm: () => void;
  className?: string;
}

/** Confirmação padrão do app: título, descrição opcional, Cancelar e a ação. */
export function ConfirmDialog({
  open,
  onOpenChange,
  trigger,
  title,
  description,
  descriptionClassName,
  children,
  confirmLabel,
  cancelLabel,
  variant,
  disabled,
  onConfirm,
  className,
}: ConfirmDialogProps) {
  const { t } = useTranslation("common");
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      {trigger ? <AlertDialogTrigger asChild>{trigger}</AlertDialogTrigger> : null}
      <AlertDialogContent className={className} {...(description ? {} : { "aria-describedby": undefined })}>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          {description ? (
            descriptionClassName ? (
              <AlertDialogDescription asChild>
                <div className={descriptionClassName}>{description}</div>
              </AlertDialogDescription>
            ) : (
              <AlertDialogDescription>{description}</AlertDialogDescription>
            )
          ) : null}
        </AlertDialogHeader>
        {children}
        <AlertDialogFooter>
          <AlertDialogCancel>{cancelLabel ?? t("actions.cancel")}</AlertDialogCancel>
          <AlertDialogAction variant={variant} disabled={disabled} onClick={onConfirm}>
            {confirmLabel}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
