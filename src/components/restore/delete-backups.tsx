// Apagar backups do próprio FreeBoost (vão para a Lixeira): botões e confirmação da tela Restauração.
// O backend relê a pasta e recusa o que estiver em uso.
import { useMutation } from "@tanstack/react-query";
import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { api } from "@/lib/api";
import { errorMessage, formatBytes } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import type { BackupFolder } from "@/lib/types";
import { errorsSummary } from "@/lib/report";

interface Request {
  folder: BackupFolder;
  names: string[];
  bytes: number;
  /** Apagar só este (o texto mostra o nome). */
  single?: string;
}

/** `ask` abre a confirmação; `dialog` tem que ser renderizado por quem usa. */
export function useDeleteBackups() {
  const { t } = useTranslation("restore");
  const [request, setRequest] = useState<Request | null>(null);

  const remove = useMutation({
    mutationFn: ({ folder, names }: Request) => api.restoreDeleteBackups(folder, names),
    onSuccess: (report) => {
      if (report.deletedFiles > 0) toast.success(i18n.t("restore:backups.delete.done", { count: report.deletedFiles }));
      if (report.errors.length > 0) {
        toast.error(i18n.t("restore:backups.delete.failed"), { description: errorsSummary(report.errors) });
      }
    },
    onError: (error) => toast.error(i18n.t("restore:backups.delete.failed"), { description: errorMessage(error) }),
    onSettled: () => void invalidate("backups", "gameBackups", "cleanupTargets"),
  });

  const dialog = (
    <ConfirmDialog
      open={request !== null}
      onOpenChange={(open) => !open && setRequest(null)}
      className="data-[size=default]:sm:max-w-lg"
      title={
        request?.single
          ? t("backups.delete.oneTitle")
          : t("backups.delete.allTitle", { count: request?.names.length ?? 0 })
      }
      description={
        request?.single ? (
          <Trans
            t={t}
            i18nKey="backups.delete.oneDescription"
            values={{ name: request.single }}
            // Linha própria; nome longo quebra nos hífens, nunca no meio da extensão.
            components={{ file: <span className="mb-1 block font-mono break-words text-foreground" /> }}
          />
        ) : (
          t("backups.delete.allDescription", { size: formatBytes(request?.bytes ?? 0) })
        )
      }
      confirmLabel={t("backups.delete.action")}
      variant="destructive"
      onConfirm={() => request && remove.mutate(request)}
    />
  );

  return { ask: setRequest, busy: remove.isPending, dialog };
}

export function DeleteBackupButton({
  name,
  disabled,
  onClick,
}: {
  name: string;
  disabled: boolean;
  onClick: () => void;
}) {
  const { t } = useTranslation("restore");
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          variant="ghost"
          size="icon"
          aria-label={t("backups.delete.label", { name })}
          disabled={disabled}
          onClick={onClick}
        >
          <Trash2 />
        </Button>
      </TooltipTrigger>
      <TooltipContent>{t("backups.delete.tooltip")}</TooltipContent>
    </Tooltip>
  );
}
