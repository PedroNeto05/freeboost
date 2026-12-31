import { memo } from "react";
import { useTranslation } from "react-i18next";

import { SettingsRow } from "@/components/layout/settings-row";
import { Badge } from "@/components/ui/badge";
import { Checkbox } from "@/components/ui/checkbox";
import { BACKUPS_TARGET_ID, type CleanupTarget } from "@/lib/types";
import { formatBytes } from "@/lib/format";

interface CleanupTargetRowProps {
  target: CleanupTarget;
  selected: boolean;
  disabled: boolean;
  onToggle: (id: string, selected: boolean) => void;
}

/** Linha de um alvo de limpeza: checkbox, nome, descrição e tamanho. A linha inteira é clicável. */
export const CleanupTargetRow = memo(function CleanupTargetRow({
  target,
  selected,
  disabled,
  onToggle,
}: CleanupTargetRowProps) {
  const { t } = useTranslation("cleanup");
  const checkboxId = `cleanup-target-${target.id}`;
  const empty = target.sizeBytes === 0 && target.fileCount === 0;

  return (
    <SettingsRow
      clickable
      htmlFor={checkboxId}
      muted={empty}
      leading={
        <Checkbox
          id={checkboxId}
          checked={selected}
          disabled={disabled}
          onCheckedChange={(checked) => onToggle(target.id, checked === true)}
        />
      }
      title={target.name}
      titleAddon={
        target.dangerous ? (
          <Badge variant="destructive">
            {target.id === BACKUPS_TARGET_ID ? t("row.noRestore") : t("row.irreversible")}
          </Badge>
        ) : null
      }
      description={
        target.parts?.length ? (
          <>
            {target.description}
            <span className="mt-1 block text-foreground tabular-nums">
              {target.parts.map((part) => `${part.label} ${formatBytes(part.sizeBytes)}`).join(" · ")}
            </span>
          </>
        ) : (
          target.description
        )
      }
      meta={
        empty ? (
          t("row.empty")
        ) : (
          <span className="flex flex-col items-end leading-tight">
            <span className="text-foreground">{formatBytes(target.sizeBytes)}</span>
            <span className="text-xs">{t("row.files", { count: target.fileCount })}</span>
          </span>
        )
      }
    />
  );
});
