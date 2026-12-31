import {
  defaultRangeExtractor,
  measureElement,
  observeElementRect,
  type Range,
  useVirtualizer,
} from "@tanstack/react-virtual";
import { type ReactNode, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import { cn } from "@/lib/utils";

/** Marca o contêiner de rolagem de cada tela (App.tsx): a lista virtualizada rola junto com a página. */
export const PAGE_SCROLL_ATTR = "data-page-scroll";

interface VirtualSettingsListProps<T> {
  items: readonly T[];
  getKey: (item: T) => string;
  renderItem: (item: T) => ReactNode;
  /** Altura estimada de uma linha (px). A real é medida (linhas de 1 ou 2 linhas de texto). */
  estimateSize: number;
  "aria-label": string;
}

const scrollerOf = (el: HTMLElement | null) => el?.closest<HTMLElement>(`[${PAGE_SCROLL_ATTR}]`) ?? null;

/**
 * Lista de linhas (SettingsRow) virtualizada que rola com a própria tela, sem rolagem interna: o layout
 * fica igual ao de uma lista comum, mas só as linhas perto da área visível são montadas. Use dentro de
 * <SettingsGroup>; as divisórias ficam por conta da lista.
 *
 * Acessibilidade: role="list"/"listitem" com aria-setsize/aria-posinset (nem todas as linhas estão no DOM).
 * A linha com o foco nunca é desmontada, mesmo rolando para longe (o Tab continua de onde estava).
 */
export function VirtualSettingsList<T>({
  items,
  getKey,
  renderItem,
  estimateSize,
  "aria-label": ariaLabel,
}: VirtualSettingsListProps<T>) {
  const listRef = useRef<HTMLDivElement>(null);
  const focusedKey = useRef<string | null>(null);
  // Distância do topo da lista ao topo do conteúdo rolável da tela.
  const [scrollMargin, setScrollMargin] = useState(0);

  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollerOf(listRef.current),
    estimateSize: () => estimateSize,
    // Telas e abas visitadas ficam montadas. Ignora as medidas de tamanho zero quando ficam ocultas.
    observeElementRect: (instance, onRect) =>
      observeElementRect(instance, (rect) => {
        if (rect.height > 0) onRect(rect);
      }),
    measureElement: (element, entry, instance) => {
      const size = measureElement(element, entry, instance);
      if (size > 0) return size;
      const index = instance.indexFromElement(element);
      return instance.itemSizeCache.get(instance.options.getItemKey(index)) ?? estimateSize;
    },
    getItemKey: (index) => getKey(items[index]),
    overscan: 8,
    scrollMargin,
    // Mantém montada a linha focada (senão o foco cairia no <body> ao rolar).
    rangeExtractor: useCallback(
      (range: Range) => {
        const indexes = defaultRangeExtractor(range);
        const key = focusedKey.current;
        if (key === null) return indexes;
        const focused = items.findIndex((item) => getKey(item) === key);
        if (focused < 0 || indexes.includes(focused)) return indexes;
        return [...indexes, focused].sort((a, b) => a - b);
      },
      [items, getKey],
    ),
  });

  // O que fica acima da lista (avisos, busca) pode mudar de altura ou quebrar linha: qualquer mudança
  // dessas muda o tamanho do conteúdo da tela, então um ResizeObserver nele basta (sem polling).
  // Com a tela escondida (display: none) não há o que medir; ao voltar, o observer dispara de novo.
  useLayoutEffect(() => {
    const list = listRef.current;
    const scroller = scrollerOf(list);
    if (!list || !scroller) return;
    const measure = () => {
      if (scroller.clientHeight === 0 || list.closest("[hidden]")) return;
      // Mesmo valor = o React ignora o setState.
      setScrollMargin(
        Math.round(list.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop),
      );
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    for (const child of scroller.children) observer.observe(child);
    return () => observer.disconnect();
  }, []);

  // Qual linha tem o foco (um listener só, na lista; as linhas não são elementos interativos).
  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const onFocusIn = (e: FocusEvent) => {
      focusedKey.current = (e.target as HTMLElement).closest<HTMLElement>("[data-key]")?.dataset.key ?? null;
    };
    const onFocusOut = (e: FocusEvent) => {
      if (!list.contains(e.relatedTarget as Node | null)) focusedKey.current = null;
    };
    list.addEventListener("focusin", onFocusIn);
    list.addEventListener("focusout", onFocusOut);
    return () => {
      list.removeEventListener("focusin", onFocusIn);
      list.removeEventListener("focusout", onFocusOut);
    };
  }, []);

  return (
    <div
      ref={listRef}
      role="list"
      aria-label={ariaLabel}
      className="relative w-full"
      style={{ height: virtualizer.getTotalSize() }}
    >
      {virtualizer.getVirtualItems().map((row) => {
        const item = items[row.index];
        return (
          <div
            key={row.key}
            ref={virtualizer.measureElement}
            data-index={row.index}
            data-key={row.key}
            role="listitem"
            aria-setsize={items.length}
            aria-posinset={row.index + 1}
            // A divisória fica no item (o SettingsRow é o último filho dele e perde a própria borda).
            className={cn("absolute top-0 left-0 w-full", row.index < items.length - 1 && "border-b border-border")}
            style={{ transform: `translateY(${row.start - scrollMargin}px)` }}
          >
            {renderItem(item)}
          </div>
        );
      })}
    </div>
  );
}
