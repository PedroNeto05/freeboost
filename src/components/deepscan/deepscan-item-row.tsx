import { memo } from "react";
import { useTranslation } from "react-i18next";

import { formatBytes, formatRelativeUnix } from "@/lib/format";
import { Checkbox } from "@/components/ui/checkbox";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import type { DeepScanItem } from "@/lib/types";
import { itemReason } from "./labels";

export const DEEPSCAN_ROW_HEIGHT = 52;

interface DeepScanItemRowProps {
  item: DeepScanItem;
  /** Motivo do grupo, já traduzido (itens de arquivo não trazem motivo próprio). */
  fallbackReason: string;
  checked: boolean;
  disabled: boolean;
  onToggle: (itemId: string) => void;
}

/** Linha da prévia de um grupo (altura fixa, usada dentro da lista virtualizada). */
export const DeepScanItemRow = memo(function DeepScanItemRow({
  item,
  fallbackReason,
  checked,
  disabled,
  onToggle,
}: DeepScanItemRowProps) {
  const { t } = useTranslation("deepscan");
  return (
    <label
      className="grid cursor-pointer grid-cols-[auto_minmax(0,1fr)_auto_5rem] items-center gap-4 py-1.5 pr-4 pl-12 transition-colors hover:bg-muted/40"
      style={{ minHeight: DEEPSCAN_ROW_HEIGHT }}
    >
      <Checkbox
        checked={checked}
        disabled={disabled}
        onCheckedChange={() => onToggle(item.id)}
        aria-label={t("item.select", { path: item.path })}
      />
      <div className="min-w-0">
        <Tooltip>
          <TooltipTrigger asChild>
            <p className="truncate font-mono text-xs">{item.path}</p>
          </TooltipTrigger>
          <TooltipContent side="top" align="start" className="max-w-xl font-mono break-all">
            {item.path}
          </TooltipContent>
        </Tooltip>
        <p className="text-[13px] break-words text-muted-foreground">{itemReason(item, fallbackReason)}</p>
      </div>
      <span className="text-xs whitespace-nowrap text-muted-foreground">
        {item.lastModified != null ? formatRelativeUnix(item.lastModified) : ""}
      </span>
      <span className="text-right text-xs tabular-nums">{item.sizeBytes > 0 ? formatBytes(item.sizeBytes) : "—"}</span>
    </label>
  );
});
