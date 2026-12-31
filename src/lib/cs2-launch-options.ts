/** Steam's language codes (Steamworks "API language code") with the tag used to show each name. */
export const LAUNCH_LANGUAGES = {
  english: "en",
  brazilian: "pt-BR",
  portuguese: "pt-PT",
  spanish: "es-ES",
  latam: "es-419",
  french: "fr",
  german: "de",
  italian: "it",
  russian: "ru",
  polish: "pl",
  turkish: "tr",
  ukrainian: "uk",
  dutch: "nl",
  swedish: "sv",
  danish: "da",
  norwegian: "no",
  finnish: "fi",
  czech: "cs",
  hungarian: "hu",
  romanian: "ro",
  bulgarian: "bg",
  greek: "el",
  arabic: "ar",
  thai: "th",
  vietnamese: "vi",
  indonesian: "id",
  japanese: "ja",
  koreana: "ko",
  schinese: "zh-Hans",
  tchinese: "zh-Hant",
} as const;

export type LaunchGroupId = "recommended" | "screen" | "performance" | "game" | "security";

export const LAUNCH_GROUPS: readonly LaunchGroupId[] = ["recommended", "screen", "performance", "game", "security"];

type LaunchParam =
  | { kind: "int"; min: number; max: number; defaultValue?: string; example: string }
  | { kind: "cfg"; example: string }
  | { kind: "map"; example: string }
  | { kind: "address"; example: string }
  | { kind: "language" };

interface LaunchOptionShape {
  id: string;
  token: string;
  group: LaunchGroupId;
  param?: LaunchParam;
  /** Has an explanation behind the (i) button (items.<id>.note). "warning" = real risk. */
  note?: "warning" | "info";
}

const size = (min: number, max: number, example: string): LaunchParam => ({ kind: "int", min, max, example });

/** Every option offered, in the order shown and written. */
const OPTIONS = [
  {
    id: "fpsMax",
    token: "+fps_max",
    group: "recommended",
    param: { kind: "int", min: 0, max: 9999, defaultValue: "999", example: "999" },
    note: "info",
  },
  { id: "console", token: "-console", group: "recommended" },
  { id: "exec", token: "+exec", group: "recommended", param: { kind: "cfg", example: "" } },
  { id: "fullscreen", token: "-fullscreen", group: "screen" },
  { id: "windowed", token: "-windowed", group: "screen" },
  { id: "sw", token: "-sw", group: "screen", note: "info" },
  { id: "noborder", token: "-noborder", group: "screen", note: "info" },
  { id: "width", token: "-w", group: "screen", param: size(320, 7680, "1280") },
  { id: "height", token: "-h", group: "screen", param: size(200, 4320, "960") },
  // Non-negative only: the engine reads a value starting with "-" as the next option.
  { id: "x", token: "-x", group: "screen", param: size(0, 16384, "0"), note: "info" },
  { id: "y", token: "-y", group: "screen", param: size(0, 16384, "0"), note: "info" },
  { id: "freq", token: "-freq", group: "screen", param: size(30, 1000, "240"), note: "info" },
  { id: "refresh", token: "-refresh", group: "screen", param: size(30, 1000, "240"), note: "info" },
  { id: "displayIndex", token: "-sdl_displayindex", group: "screen", param: size(0, 15, "1"), note: "info" },
  { id: "vulkan", token: "-vulkan", group: "performance", note: "info" },
  { id: "dx11", token: "-dx11", group: "performance", note: "info" },
  { id: "high", token: "-high", group: "performance", note: "warning" },
  { id: "threads", token: "-threads", group: "performance", param: size(1, 128, "8"), note: "warning" },
  {
    id: "mainThreadPriority",
    token: "-mainthreadpriority",
    group: "performance",
    param: size(0, 2, "2"),
    note: "warning",
  },
  { id: "noreflex", token: "-noreflex", group: "performance", note: "warning" },
  { id: "language", token: "-language", group: "game", param: { kind: "language" }, note: "info" },
  { id: "condebug", token: "-condebug", group: "game", note: "info" },
  { id: "novid", token: "-novid", group: "game", note: "info" },
  { id: "joy", token: "-joy", group: "game", note: "info" },
  { id: "nojoy", token: "-nojoy", group: "game", note: "info" },
  { id: "autoconfig", token: "-autoconfig", group: "game", note: "warning" },
  { id: "map", token: "+map", group: "game", param: { kind: "map", example: "de_dust2" }, note: "info" },
  {
    id: "connect",
    token: "+connect",
    group: "game",
    param: { kind: "address", example: "10.0.0.5:27015" },
    note: "info",
  },
  { id: "worldwide", token: "-worldwide", group: "game", note: "info" },
  { id: "perfectworld", token: "-perfectworld", group: "game", note: "warning" },
  { id: "allowThirdParty", token: "-allow_third_party_software", group: "security", note: "warning" },
  { id: "workshopFilter", token: "-disable_workshop_command_filtering", group: "security", note: "warning" },
  { id: "insecure", token: "-insecure", group: "security", note: "warning" },
] as const satisfies readonly LaunchOptionShape[];

export type LaunchOptionId = (typeof OPTIONS)[number]["id"];
export type LaunchOption = LaunchOptionShape & { id: LaunchOptionId };
export const LAUNCH_OPTIONS: readonly LaunchOption[] = OPTIONS;
export type LaunchOptionValues = Partial<Record<LaunchOptionId, string>>;

/** Options that never go out together: ticking one unticks the others. */
const EXCLUSIVE: readonly (readonly LaunchOptionId[])[] = [
  ["fullscreen", "windowed"],
  ["fullscreen", "sw"],
  ["windowed", "sw"],
  ["freq", "refresh"],
  ["vulkan", "dx11"],
  ["joy", "nojoy"],
  ["map", "connect"],
  ["worldwide", "perfectworld"],
];

export function toggleLaunchOption(
  selected: readonly LaunchOptionId[],
  id: LaunchOptionId,
  checked: boolean,
): LaunchOptionId[] {
  if (!checked) return selected.filter((other) => other !== id);
  const rivals = new Set(EXCLUSIVE.filter((pair) => pair.includes(id)).flat());
  return [...selected.filter((other) => !rivals.has(other)), id];
}

/** A selected option that needs another one to make sense. */
export function launchOptionHint(id: LaunchOptionId, selected: readonly LaunchOptionId[]) {
  if (!selected.includes(id)) return undefined;
  if ((id === "width" && !selected.includes("height")) || (id === "height" && !selected.includes("width"))) {
    return "pair" as const;
  }
  if (id === "noborder" && !selected.includes("windowed") && !selected.includes("sw")) return "noborder" as const;
  return undefined;
}

export type LaunchValidationError =
  | "required"
  | "requiredLanguage"
  | "invalidNumber"
  | "outOfRange"
  | "invalidCfgName"
  | "invalidMap"
  | "invalidAddress";

type ValidationResult = { valid: true; value: string } | { valid: false; error: LaunchValidationError };

const invalid = (error: LaunchValidationError): ValidationResult => ({ valid: false, error });

export function launchOptionRawValue(option: LaunchOption, values: LaunchOptionValues): string {
  const fallback = option.param?.kind === "int" ? (option.param.defaultValue ?? "") : "";
  return values[option.id] ?? fallback;
}

// Every value is matched whole against a closed alphabet (no spaces, quotes, ";" or leading "-"/"+"),
// so a field can never add another option to the line.
export function validateOptionValue(option: LaunchOption, values: LaunchOptionValues): ValidationResult {
  const { param } = option;
  if (!param) return { valid: true, value: "" };
  const raw = launchOptionRawValue(option, values);

  if (param.kind === "language") {
    return Object.keys(LAUNCH_LANGUAGES).includes(raw) ? { valid: true, value: raw } : invalid("requiredLanguage");
  }
  if (raw === "") return invalid("required");
  if (param.kind === "cfg") {
    return /^[A-Za-z0-9][A-Za-z0-9_-]{0,59}(\.cfg)?$/i.test(raw)
      ? { valid: true, value: raw }
      : invalid("invalidCfgName");
  }
  if (param.kind === "map") {
    return /^[A-Za-z0-9_]{1,64}$/.test(raw) && raw.length === raw.trim().length
      ? { valid: true, value: raw }
      : invalid("invalidMap");
  }
  if (param.kind === "address") {
    const match = /^[A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?(?::(\d{1,5}))?$/.exec(raw);
    const port = match?.[1] === undefined ? undefined : Number(match[1]);
    return match && (port === undefined || (port >= 1 && port <= 65535))
      ? { valid: true, value: raw }
      : invalid("invalidAddress");
  }

  if (!/^\d+$/.test(raw)) return invalid("invalidNumber");
  const number = Number(raw);
  if (number < param.min || number > param.max) return invalid("outOfRange");
  return { valid: true, value: String(number) };
}

/** The text of one option, or "" while its value is invalid. */
export function formatLaunchOption(option: LaunchOption, values: LaunchOptionValues = {}): string {
  const result = validateOptionValue(option, values);
  if (!result.valid) return "";
  return result.value ? `${option.token} ${result.value}` : option.token;
}

export function getDefaultSelectedIds(): LaunchOptionId[] {
  return ["fpsMax"];
}

export function buildLaunchOptions(selected: Iterable<LaunchOptionId>, values: LaunchOptionValues = {}): string {
  const selectedIds = new Set(selected);
  return LAUNCH_OPTIONS.filter((option) => selectedIds.has(option.id))
    .map((option) => formatLaunchOption(option, values))
    .filter(Boolean)
    .join(" ");
}
