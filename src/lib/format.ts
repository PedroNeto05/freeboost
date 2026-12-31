// Helpers de formatação — único lugar para tamanhos, números, datas e mensagens de erro.
// Seguem o idioma atual da interface (en-US / pt-BR). Um componente que mostra o resultado precisa
// re-renderizar quando o idioma muda: use `useTranslation()` (ou `useLanguage()`) nele.
import { isTauri } from "@tauri-apps/api/core";
import prettyBytes from "pretty-bytes";
import i18n, { currentLanguage, INTL_LOCALE } from "./i18n";
import type { ToolRun } from "@/stores/tool-runs";

function locale(): string {
  return INTL_LOCALE[currentLanguage()];
}

/** Um formatador por locale + opções (criar Intl.* a cada chamada é caro). */
function cached<T>(make: (locale: string) => T): () => T {
  const cache = new Map<string, T>();
  return () => {
    const loc = locale();
    let fmt = cache.get(loc);
    if (!fmt) {
      fmt = make(loc);
      cache.set(loc, fmt);
    }
    return fmt;
  };
}

/**
 * Bytes -> "16 GB", "476,9 GB" / "476.9 GB". Usa base binária (como o Windows Explorer) mas com
 * os sufixos que o Windows mostra (GB em vez de GiB).
 */
export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes)) return "—";
  return prettyBytes(Math.max(0, bytes), { locale: locale(), binary: true, maximumFractionDigits: 1 }).replace(
    "iB",
    "B",
  );
}

/** 0–100 -> "42%". */
export function formatPercent(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return `${Math.round(value)}%`;
}

/** Segundos -> "3d 4h 12min" / "4h 12min" / "12min" (en: "3d 4h 12m"). */
export function formatUptime(secs: number | null | undefined): string {
  if (secs == null || !Number.isFinite(secs)) return "—";
  const days = Math.floor(secs / 86_400);
  const hours = Math.floor((secs % 86_400) / 3_600);
  const minutes = Math.floor((secs % 3_600) / 60);
  if (days > 0) return i18n.t("common:units.uptimeDays", { days, hours, minutes });
  if (hours > 0) return i18n.t("common:units.uptimeHours", { hours, minutes });
  return i18n.t("common:units.uptimeMinutes", { minutes });
}

const numberFmt = cached((loc) => new Intl.NumberFormat(loc));
export function formatNumber(n: number): string {
  return numberFmt().format(n);
}

const exactFmt = cached((loc) => new Intl.NumberFormat(loc, { maximumFractionDigits: 20, useGrouping: false }));
/** Um valor de configuração como está, sem arredondar nem separar milhar: "1,132763" (en: "1.132763"). */
export function formatExact(n: number): string {
  return exactFmt().format(n);
}

const dateFmt = cached((loc) => new Intl.DateTimeFormat(loc, { dateStyle: "short" }));
const timeFmt = cached((loc) => new Intl.DateTimeFormat(loc, { timeStyle: "short" }));

/** "20/12/2026 01:30" (en: "12/20/26 1:30 AM") a partir de milissegundos. */
export function formatDateTime(ms: number): string {
  const d = new Date(ms);
  return `${dateFmt().format(d)} ${timeFmt().format(d)}`;
}

/** Igual a formatDateTime, mas recebe segundos Unix (formato usado pelo backend). */
export function formatUnixDateTime(secs: number): string {
  return formatDateTime(secs * 1000);
}

const rtf = cached((loc) => new Intl.RelativeTimeFormat(loc, { numeric: "auto" }));
const RELATIVE_UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["year", 31_536_000],
  ["month", 2_592_000],
  ["week", 604_800],
  ["day", 86_400],
  ["hour", 3_600],
  ["minute", 60],
];

/** "há 3 meses" / "3 months ago" a partir de segundos Unix. */
export function formatRelativeUnix(secs: number | null): string {
  if (secs == null) return "—";
  const diff = secs - Date.now() / 1000;
  for (const [unit, size] of RELATIVE_UNITS) {
    if (Math.abs(diff) >= size) return rtf().format(Math.trunc(diff / size), unit);
  }
  return rtf().format(0, "second");
}

const tenthsFmt = cached((loc) => new Intl.NumberFormat(loc, { maximumFractionDigits: 1 }));

const fixedTenthsFmt = cached(
  (loc) => new Intl.NumberFormat(loc, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
);
/** Sempre com uma casa: "0,0" / "9,8" (en: "9.8"). */
export function formatTenths(n: number): string {
  return fixedTenthsFmt().format(n);
}

const hzFmt = cached((loc) => new Intl.NumberFormat(loc, { maximumFractionDigits: 2 }));

/** "144 Hz" / "59,94 Hz" (en: "59.94 Hz"). */
export function formatHz(hz: number): string {
  return `${hzFmt().format(hz)} Hz`;
}

/** "12,3 s" / "12.3 s" / "2 min 05 s". */
export function formatDuration(ms: number): string {
  // Arredonda antes de dividir: 59,96 s vira "1 min 00 s", nunca "60 s" nem "1 min 60 s".
  const tenths = Math.round(Math.max(0, ms) / 100);
  if (tenths < 600) {
    return i18n.t("common:units.seconds", { value: tenthsFmt().format(tenths / 10) });
  }
  const totalSecs = Math.round(ms / 1000);
  const hours = Math.floor(totalSecs / 3600);
  const minutes = Math.floor((totalSecs % 3600) / 60);
  const seconds = String(totalSecs % 60).padStart(2, "0");
  if (hours > 0) return i18n.t("common:units.hoursMinutesSeconds", { hours, minutes, seconds });
  return i18n.t("common:units.minutesSeconds", { minutes, seconds });
}

export function formatToolRun({ outcome, endedAt, durationMs }: ToolRun, now = Date.now()) {
  const ended = new Date(endedAt);
  const time = timeFmt().format(ended);
  const label =
    ended.toDateString() === new Date(now).toDateString()
      ? i18n.t(`common:toolRun.${outcome}`, { time })
      : i18n.t(`common:toolRun.dated.${outcome}`, { date: dateFmt().format(ended), time });
  const duration =
    durationMs >= 60_000 ? i18n.t("common:toolRun.duration", { duration: formatDuration(durationMs) }) : null;
  return { label, duration };
}

/** Mensagem legível de um erro do invoke() (o backend rejeita com string já no idioma atual). */
export function errorMessage(error: unknown): string {
  if (!isTauri()) return i18n.t("common:errors.onlyInApp");
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return i18n.t("common:errors.unknown");
}
