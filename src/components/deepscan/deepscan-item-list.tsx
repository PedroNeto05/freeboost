import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";

import type { DeepScanGroup } from "@/lib/types";
import { DEEPSCAN_ROW_HEIGHT, DeepScanItemRow } from "./deepscan-item-row";
import { groupName, groupReason } from "./labels";

const MAX_LIST_HEIGHT = 384;

interface DeepScanItemListProps {
  group: DeepScanGroup;
  groupChecked: boolean;
  checkedItems: ReadonlySet<string>;
  disabled: boolean;
  onToggleItem: (group: DeepScanGroup, itemId: string) => void;
}

/** Lista virtualizada da prévia (até 500 itens por grupo; só as linhas visíveis são montadas). */
export function DeepScanItemList({ group, groupChecked, checkedItems, disabled, onToggleItem }: DeepScanItemListProps) {
  const { t } = useTranslation("deepscan");
  const parentRef = useRef<HTMLDivElement>(null);
  const items = group.items;
  // Traduzido uma vez por render da lista (não por linha); as linhas de registro têm o próprio motivo.
  const fallbackReason = groupReason(group);

  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => DEEPSCAN_ROW_HEIGHT,
    // Um motivo longo quebra em mais linhas: cada linha é medida (sem layout, vale a altura mínima).
    measureElement: (element) => (element as HTMLElement).offsetHeight || DEEPSCAN_ROW_HEIGHT,
    overscan: 8,
  });

  const onToggle = useCallback((itemId: string) => onToggleItem(group, itemId), [group, onToggleItem]);

  return (
    <div
      ref={parentRef}
      role="list"
      aria-label={t("group.listLabel", { name: groupName(group) })}
      className="overflow-y-auto"
      style={{ height: Math.min(virtualizer.getTotalSize(), MAX_LIST_HEIGHT) }}
    >
      <div className="relative w-full" style={{ height: virtualizer.getTotalSize() }}>
        {virtualizer.getVirtualItems().map((row) => {
          const item = items[row.index];
          return (
            <div
              key={item.id}
              ref={virtualizer.measureElement}
              data-index={row.index}
              role="listitem"
              className="absolute top-0 left-0 w-full"
              style={{ transform: `translateY(${row.start}px)` }}
            >
              <DeepScanItemRow
                item={item}
                fallbackReason={fallbackReason}
                checked={groupChecked || checkedItems.has(item.id)}
                disabled={disabled}
                onToggle={onToggle}
              />
            </div>
          );
        })}
      </div>
    </div>
  );
}
