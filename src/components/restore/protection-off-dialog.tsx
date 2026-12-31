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
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { openProtectionSettings } from "./open-protection-settings";

interface ProtectionOffDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Mensagem do backend explicando que a Proteção do Sistema está desligada. */
  message: string;
  /** Texto do botão que segue sem ponto de restauração (ex.: "Aplicar sem ponto"). */
  continueLabel: string;
  onContinue: () => void;
}

/** Proteção do Sistema desligada: seguir sem ponto, abrir a configuração do Windows ou cancelar. */
export function ProtectionOffDialog({
  open,
  onOpenChange,
  message,
  continueLabel,
  onContinue,
}: ProtectionOffDialogProps) {
  const { t } = useTranslation(["restore", "common"]);
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent className="sm:max-w-md!">
        <AlertDialogHeader>
          <AlertDialogTitle>{t("protection.offTitle")}</AlertDialogTitle>
          <AlertDialogDescription asChild>
            <div className="flex flex-col gap-3">
              <p>{message}</p>
              <p>{t("protection.offHint")}</p>
            </div>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t("common:actions.cancel")}</AlertDialogCancel>
          <Button variant="outline" onClick={openProtectionSettings}>
            {t("protection.open")}
          </Button>
          <AlertDialogAction onClick={onContinue}>{continueLabel}</AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
