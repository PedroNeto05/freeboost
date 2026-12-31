// Ordem das listas de coisas para apagar: do que mais ocupa espaço para o que menos ocupa.
// Só muda a ordem na tela (nunca a lista original): a seleção é por id.
import { currentLanguage, INTL_LOCALE } from "./i18n";

interface Sized {
  bytes: number;
  name: string;
  /** Desempate de quem não ocupa espaço (entradas do registro): quem tem mais itens primeiro. */
  count?: number;
}

/** Maior primeiro; sem tamanho no fim (por `count`); empate por nome no idioma atual. */
export function sortBySize<T>(list: readonly T[], sized: (entry: T) => Sized): T[] {
  const collator = new Intl.Collator(INTL_LOCALE[currentLanguage()], { numeric: true });
  return list
    .map((entry) => ({ entry, ...sized(entry) }))
    .sort(
      (a, b) =>
        b.bytes - a.bytes || (a.bytes === 0 ? (b.count ?? 0) - (a.count ?? 0) : 0) || collator.compare(a.name, b.name),
    )
    .map(({ entry }) => entry);
}
