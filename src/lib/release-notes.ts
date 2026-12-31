// Notas da versão bilíngues (CHANGELOG.md -> Release -> latest.json -> diálogo de atualização).
// Cada versão traz os dois idiomas no mesmo bloco, cada metade aberta por um marcador numa linha só:
//
//   <!-- lang:en -->
//   First public release…
//   <!-- lang:pt-BR -->
//   Primeira versão pública…
//
// O marcador é um comentário HTML: invisível no GitHub. O app mostra só a metade do idioma atual.
import type { Language } from "./i18n";

const MARKER = /^[ \t]*<!--\s*lang:\s*([A-Za-z-]+)\s*-->[ \t]*$/gm;

/** Metade das notas no idioma pedido; sem ela, a inglesa; sem marcadores, o texto inteiro. */
export function localizedNotes(body: string | null | undefined, language: Language): string | undefined {
  const text = body?.trim();
  if (!text) return undefined;
  const marks = [...text.matchAll(MARKER)];
  if (marks.length === 0) return text;
  const sections = new Map<string, string>();
  marks.forEach((mark, i) => {
    const start = (mark.index ?? 0) + mark[0].length;
    const end = i + 1 < marks.length ? (marks[i + 1].index ?? text.length) : text.length;
    sections.set(mark[1], text.slice(start, end).trim());
  });
  return sections.get(language) || sections.get("en") || [...sections.values()].find(Boolean) || undefined;
}
