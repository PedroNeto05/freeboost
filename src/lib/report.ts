// Resumo de um relatório de limpeza (Limpeza, Deep Scan e backups).
import { formatBytes } from "./format";
import i18n from "./i18n";
import type { CleanupReport } from "./types";

/** Quando tudo foi para a Lixeira, não dizer "0 B liberados". */
export const showsFreed = (report: CleanupReport) => report.freedBytes > 0 || !report.recycledBytes;

/** Cada tela tem os seus textos ("arquivos" na Limpeza, "itens" no Deep Scan). */
interface ReportTexts {
  freed: (size: string) => string;
  recycled: (size: string) => string;
  deleted: (count: number) => string;
  skipped: (count: number) => string;
}

export function reportSummary(report: CleanupReport, text: ReportTexts): string {
  return [
    showsFreed(report) && text.freed(formatBytes(report.freedBytes)),
    !!report.recycledBytes && text.recycled(formatBytes(report.recycledBytes)),
    text.deleted(report.deletedFiles),
    report.skippedFiles > 0 && text.skipped(report.skippedFiles),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** Até `max` mensagens de erro do relatório, para a descrição de um toast. */
export function errorsSummary(errors: string[], max = 3): string | undefined {
  if (errors.length === 0) return undefined;
  const shown = errors.slice(0, max).join(" · ");
  const rest = errors.length - max;
  return rest > 0 ? `${shown} · ${i18n.t("deepscan:done.moreWarnings", { count: rest })}` : shown;
}
