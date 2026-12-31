import type { DeepScanGroup, DeepScanItem } from "@/lib/types";

/** Grupo que pede confirmação antes de limpar (registro ou marcado para revisar). */
const isRiskyGroup = (g: DeepScanGroup) => g.kind === "registry" || !g.safe;

/** id do item -> (item, grupo). */
export type ItemIndex = ReadonlyMap<string, { item: DeepScanItem; group: DeepScanGroup }>;

export interface SelectionSummary {
  bytes: number;
  count: number;
  /** Inclui pastas órfãs (aviso de configurações salvas antes de mandar para a Lixeira). */
  folders: boolean;
  /** Inclui qualquer item que não é pasta órfã (arquivos apagados para sempre, registro...). */
  others: boolean;
  /** Pede confirmação. */
  risky: boolean;
  /**
   * Só pastas órfãs: o diálogo fala só da Lixeira. Com qualquer outro item junto (mesmo de grupo seguro, que é
   * apagado para sempre), vale o diálogo geral com o aviso das pastas.
   */
  onlyFolders: boolean;
}

export function buildItemIndex(groups: readonly DeepScanGroup[]): ItemIndex {
  const map = new Map<string, { item: DeepScanItem; group: DeepScanGroup }>();
  for (const group of groups) {
    for (const item of group.items) map.set(item.id, { item, group });
  }
  return map;
}

/** Soma da seleção atual (grupos inteiros + itens avulsos). */
export function summarizeSelection(
  groups: readonly DeepScanGroup[],
  checkedGroups: ReadonlySet<string>,
  checkedItems: ReadonlySet<string>,
  itemIndex: ItemIndex,
): SelectionSummary {
  let bytes = 0;
  let count = 0;
  let folders = false;
  let others = false;
  let risky = false;
  const mark = (group: DeepScanGroup) => {
    if (group.kind === "folders") folders = true;
    else others = true;
    risky ||= isRiskyGroup(group);
  };
  for (const group of groups) {
    if (!checkedGroups.has(group.id)) continue;
    bytes += group.totalBytes;
    count += group.itemCount;
    mark(group);
  }
  for (const id of checkedItems) {
    const entry = itemIndex.get(id);
    if (!entry) continue;
    bytes += entry.item.sizeBytes;
    count += 1;
    mark(entry.group);
  }
  return { bytes, count, folders, others, risky, onlyFolders: folders && !others };
}
