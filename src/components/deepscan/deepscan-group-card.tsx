import { ChevronRight } from "lucide-react";
import { memo, useState } from "react";
import { useTranslation } from "react-i18next";

import { formatBytes, formatNumber } from "@/lib/format";
import { Checkbox } from "@/components/ui/checkbox";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import type { DeepScanGroup } from "@/lib/types";
import { DeepScanItemList } from "./deepscan-item-list";
import { groupDescription, groupName } from "./labels";
import { StatusMessage } from "@/components/layout/status-message";

interface DeepScanGroupCardProps {
  group: DeepScanGroup;
  checked: boolean;
  checkedItems: ReadonlySet<string>;
  disabled: boolean;
  onToggleGroup: (group: DeepScanGroup) => void;
  onToggleItem: (group: DeepScanGroup, itemId: string) => void;
}

/** Linha expansível de um grupo de resultados (dentro de um SettingsGroup). */
export const DeepScanGroupCard = memo(function DeepScanGroupCard({
  group,
  checked,
  checkedItems,
  disabled,
  onToggleGroup,
  onToggleItem,
}: DeepScanGroupCardProps) {
  const { t } = useTranslation("deepscan");
  const [open, setOpen] = useState(false);
  const isRegistry = group.kind === "registry";
  const name = groupName(group);
  const showRegistryBadge = isRegistry && !name.startsWith(`${t("group.registry")}:`);

  let partial = 0;
  if (!checked) for (const item of group.items) if (checkedItems.has(item.id)) partial++;

  return (
    <Collapsible open={open} onOpenChange={setOpen}>
      <div className="flex min-h-16 items-center gap-4 px-4 py-3">
        <Checkbox
          checked={checked}
          disabled={disabled}
          onCheckedChange={() => onToggleGroup(group)}
          aria-label={t("group.selectAll", { name })}
        />
        <CollapsibleTrigger className="group/trigger -my-3 flex min-w-0 flex-1 items-center gap-4 self-stretch rounded-md py-3 text-left outline-none hover:bg-muted/40 focus-visible:ring-3 focus-visible:ring-ring">
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[15px] font-medium">
              {name}
              {showRegistryBadge ? (
                <span className="text-xs font-normal text-muted-foreground">{t("group.registry")}</span>
              ) : null}
              {!group.safe ? <span className="text-[13px] font-medium text-warning">{t("group.review")}</span> : null}
            </div>
            <p className="text-sm text-muted-foreground">{groupDescription(group)}</p>
          </div>
          <div className="shrink-0 text-right leading-tight">
            <div className="text-sm tabular-nums">{group.totalBytes > 0 ? formatBytes(group.totalBytes) : "—"}</div>
            <div className="text-xs text-muted-foreground tabular-nums">
              {partial > 0
                ? t("group.partial", { partial: formatNumber(partial), count: group.itemCount })
                : t("group.items", { count: group.itemCount })}
            </div>
          </div>
          <ChevronRight className="size-5 shrink-0 text-muted-foreground transition-transform group-data-[state=open]/trigger:rotate-90" />
        </CollapsibleTrigger>
      </div>

      <CollapsibleContent className="border-t bg-background/40">
        {isRegistry ? (
          <p className="border-b px-4 py-3 text-sm leading-relaxed text-muted-foreground">{t("group.backupNote")}</p>
        ) : null}
        {group.kind === "folders" ? (
          <p className="border-b px-4 py-3 text-sm leading-relaxed text-muted-foreground">{t("group.recycleNote")}</p>
        ) : null}
        {group.items.length > 0 ? (
          <DeepScanItemList
            group={group}
            groupChecked={checked}
            checkedItems={checkedItems}
            disabled={disabled}
            onToggleItem={onToggleItem}
          />
        ) : (
          <p className="px-4 py-6 text-center text-sm text-muted-foreground">{t("group.noItems")}</p>
        )}
        {group.itemCount > group.items.length ? (
          <p className="border-t px-4 py-3 text-sm text-muted-foreground">
            {t("group.showing", {
              shown: formatNumber(group.items.length),
              total: formatNumber(group.itemCount),
            })}
          </p>
        ) : null}
        {group.truncated ? (
          <StatusMessage tone="warning" className="mx-4 my-2">
            {t("group.truncated", { total: formatNumber(group.itemCount) })}
          </StatusMessage>
        ) : null}
      </CollapsibleContent>
    </Collapsible>
  );
});
