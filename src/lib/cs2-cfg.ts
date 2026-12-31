// CS2 .cfg engine: reads the settings a screen knows about and writes back only the ones the person
// changed. Pure and lossless: parsing and editing use one char per byte. UTF-8 decoding is only for display.

/** One setting the screen shows. The screen owns the list; the engine has no command names of its own. */
type NumericSetting = {
  name: string;
  type: "number";
  default: number;
  min: number;
  max: number;
  integer?: boolean;
  /** A preset command can set this value as a side effect. */
  preset?: { command: string; values: Readonly<Record<string, number | undefined>> };
};

export type CfgSetting = (
  | { name: string; type: "boolean"; default: boolean }
  | NumericSetting
  | { name: string; type: "choice"; default: number; values: readonly number[] }
) & {
  /** Old command that held this value: never read, only reported. Settings may share one. */
  legacy?: string;
};

export type CfgValue = number | boolean;
/** Screen state, keyed by the setting name. */
export type CfgValues = Record<string, CfgValue>;

export const CFG_MAX_BYTES = 1024 * 1024;

export type CfgErrorCode = "tooLarge" | "utf16" | "binary" | "invalidValue";

export class CfgError extends Error {
  constructor(readonly code: CfgErrorCode) {
    super(code);
    this.name = "CfgError";
  }
}

export type CfgNotice =
  /**
   * The file has a value the screen can't show: kept as it is unless the person changes that setting. `ignored`: the
   * game rejects the line itself (not a plain integer), so it is never read nor rewritten.
   */
  | { kind: "invalidValue"; name: string; raw: string; ignored?: true }
  /** `exec file` runs after these settings and may override them. */
  | { kind: "exec"; file: string; settings: string[] }
  /** A key bind or alias changes this setting while playing. */
  | { kind: "override"; name: string; via: "bind" | "alias" }
  /** Old names set by the file while no current name of theirs is: the screen shows the default. */
  | { kind: "legacy"; names: string[] };

export interface CfgRead {
  name: string;
  value: CfgValue;
  /** Text of the value in the file. */
  raw: string;
}

export interface CfgImport {
  bytes: Uint8Array;
  /** What the screen should show: the file's values over the defaults. */
  values: CfgValues;
  /** Settings of the screen found in the file with a usable value. */
  read: CfgRead[];
  /** Settings of the screen the file doesn't set: the screen shows their default. */
  missing: string[];
  /** Non-blank lines without any setting of the screen. */
  otherLines: number;
  notices: CfgNotice[];
}

export interface CfgChange {
  name: string;
  /** Text in the imported file; `null` when an explicit assignment is being added. */
  before: string | null;
  after: string;
}

export interface CfgExport {
  bytes: Uint8Array;
  changed: CfgChange[];
  added: CfgChange[];
  /** Notices of the exported file. */
  notices: CfgNotice[];
}

// ASCII only, so it reads the same in any encoding.
export const BLOCK_BEGIN = "// [FreeBoost configurator] begin";
export const BLOCK_END = "// [FreeBoost configurator] end";

interface Token {
  /** Span of the content (without quotes) in the file. */
  start: number;
  end: number;
  text: string;
}

interface Command {
  tokens: Token[];
}

interface Line {
  start: number;
  end: number;
  eol: string;
  commands: Command[];
}

const BOM = "\xEF\xBB\xBF";

/** 1 byte = 1 char (TextDecoder("latin1") is windows-1252, which is not). */
function decode(bytes: Uint8Array): string {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return text;
}

function encode(text: string): Uint8Array {
  return Uint8Array.from(text, (c) => c.charCodeAt(0));
}

const utf8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

function displayText(text: string): string {
  if (!/[\x80-\xff]/.test(text)) return text;
  try {
    return utf8.decode(encode(text));
  } catch {
    return text;
  }
}

function parseLine(text: string, start: number, end: number): Command[] {
  const commands: Command[] = [];
  let tokens: Token[] = [];
  const flush = () => {
    if (tokens.length > 0) commands.push({ tokens });
    tokens = [];
  };
  const push = (from: number, to: number) => tokens.push({ start: from, end: to, text: text.slice(from, to) });
  const comment = (i: number) => text[i] === "/" && text[i + 1] === "/";
  let i = start;
  while (i < end) {
    const c = text[i];
    if (c <= " ") i++;
    else if (comment(i)) break;
    else if (c === ";") {
      flush();
      i++;
    } else if (c === '"') {
      let close = i + 1;
      while (close < end && text[close] !== '"') close++;
      push(i + 1, close);
      i = close + 1;
    } else {
      let j = i;
      while (j < end && text[j] > " " && text[j] !== ";" && text[j] !== '"' && !comment(j)) j++;
      push(i, j);
      i = j;
    }
  }
  flush();
  return commands;
}

function parseLines(text: string): Line[] {
  const lines: Line[] = [];
  let start = text.startsWith(BOM) ? BOM.length : 0;
  const breaks = /\r\n|\n|\r/g;
  breaks.lastIndex = start;
  while (start < text.length) {
    const found = breaks.exec(text);
    const end = found ? found.index : text.length;
    const eol = found ? found[0] : "";
    lines.push({ start, end, eol, commands: parseLine(text, start, end) });
    start = end + eol.length;
  }
  return lines;
}

interface Occurrence {
  value: Token;
  /** Position of the command among all commands of the file. */
  order: number;
  /** Insert an explicit override here when the value comes from a preset command. */
  insertAfter?: number;
}

interface Analysis {
  lines: Line[];
  /** Last top-level occurrence of each setting that has a value the game takes. */
  effective: Map<string, Occurrence>;
  notices: CfgNotice[];
  otherLines: number;
}

function analyze(text: string, settings: readonly CfgSetting[]): Analysis {
  const names = new Map(settings.map((s) => [s.name.toLowerCase(), s.name]));
  const lines = parseLines(text);
  const effective = new Map<string, Occurrence>();
  const execs: { file: string; order: number }[] = [];
  const overrides = new Map<string, Extract<CfgNotice, { kind: "override" }>>();
  const ignored = new Map<string, string>();
  const byName = new Map(settings.map((s) => [s.name, s]));
  const presets = new Map<string, { name: string; values: Readonly<Record<string, number | undefined>> }[]>();
  for (const setting of settings) {
    if (setting.type !== "number" || !setting.preset) continue;
    const targets = presets.get(setting.preset.command) ?? [];
    targets.push({ name: setting.name, values: setting.preset.values });
    presets.set(setting.preset.command, targets);
  }
  // Old name -> the current settings that replaced it.
  const legacy = new Map<string, string[]>();
  for (const { name, legacy: old } of settings) if (old) legacy.set(old, [...(legacy.get(old) ?? []), name]);
  const usedCommands = new Set<string>();
  let otherLines = 0;
  let order = 0;

  for (const line of lines) {
    let hasSetting = false;
    for (const { tokens } of line.commands) {
      order++;
      const command = tokens[0].text.toLowerCase();
      const name = names.get(command);
      const targets = presets.get(command);
      if (tokens.length > 1) usedCommands.add(command);
      if (name !== undefined && tokens.length > 1) {
        hasSetting = true;
        // A failed line changes nothing in the game: an earlier valid one stays in effect.
        if (isRejected(byName.get(name)!, tokens[1].text)) ignored.set(name, tokens[1].text);
        else effective.set(name, { value: tokens[1], order });
      } else if (targets && tokens.length > 1 && /^[+-]?\d+$/.test(tokens[1].text)) {
        const number = String(Number(tokens[1].text));
        const end = tokens[tokens.length - 1].end;
        const insertAfter = text[end] === '"' ? end + 1 : end;
        for (const target of targets) {
          const value = target.values[number];
          if (value === undefined) continue;
          hasSetting = true;
          effective.set(target.name, { value: { start: end, end, text: String(value) }, order, insertAfter });
        }
      } else if ((command === "exec" || command === "execifexists") && tokens.length > 1) {
        execs.push({ file: tokens[1].text, order });
      } else if ((command === "bind" || command === "alias") && tokens.length > 2) {
        // Only looked at to warn: what's inside a bind or alias is never read as a value or changed.
        const inner = tokens
          .slice(2)
          .map((t) => t.text)
          .join(" ");
        for (const part of inner.split(";")) {
          const words = part.trim().toLowerCase().split(/\s+/);
          const toggles = words[0] === "toggle" || words[0] === "incrementvar";
          const target = names.get(words[toggles ? 1 : 0] ?? "");
          // A bare name only prints the current value.
          if (target !== undefined && (toggles || words.length > 1))
            overrides.set(`${command} ${target}`, { kind: "override", name: target, via: command });
        }
      }
    }
    if (!hasSetting && text.slice(line.start, line.end).trim() !== "") otherLines++;
  }

  const notices: CfgNotice[] = [];
  for (const setting of settings) {
    const rejected = ignored.get(setting.name);
    if (rejected !== undefined)
      notices.push({ kind: "invalidValue", name: setting.name, raw: displayText(rejected), ignored: true });
    const found = effective.get(setting.name);
    if (found && parseValue(setting, found.value.text) === null)
      notices.push({ kind: "invalidValue", name: setting.name, raw: displayText(found.value.text) });
  }
  const seenExecs = new Set<string>();
  for (const exec of execs) {
    const before = [...effective].filter(([, o]) => o.order < exec.order).map(([name]) => name);
    if (before.length === 0) continue;
    const file = displayText(exec.file);
    const key = JSON.stringify([file, before]);
    if (seenExecs.has(key)) continue;
    seenExecs.add(key);
    notices.push({ kind: "exec", file, settings: before });
  }
  notices.push(...overrides.values());
  const unread = [...legacy]
    .filter(([old, current]) => usedCommands.has(old.toLowerCase()) && !current.some((n) => effective.has(n)))
    .map(([old]) => old);
  if (unread.length > 0) notices.push({ kind: "legacy", names: unread });
  return { lines, effective, notices, otherLines };
}

/**
 * Integer convars fail to parse anything but a plain integer ("4.4" and "8.0" stop at the dot) and keep the old
 * value: proven in the game's console. Choices are integers too.
 */
function isRejected(setting: CfgSetting, raw: string): boolean {
  const integral = setting.type === "choice" || (setting.type === "number" && setting.integer === true);
  return integral && !/^[+-]?\d+$/.test(raw);
}

/** `null` when the screen can't represent the text (never clamped). */
function parseValue(setting: CfgSetting, raw: string): CfgValue | null {
  if (setting.type === "boolean") {
    const lower = raw.toLowerCase();
    if (lower === "1" || lower === "true") return true;
    return lower === "0" || lower === "false" ? false : null;
  }
  if (isRejected(setting, raw) || !/^[+-]?(\d+(\.\d*)?|\.\d+)$/.test(raw)) return null;
  return isValid(setting, Number(raw)) ? Number(raw) : null;
}

function isValid(setting: CfgSetting, value: CfgValue): boolean {
  if (setting.type === "boolean") return typeof value === "boolean";
  if (typeof value !== "number" || !Number.isFinite(value)) return false;
  if (setting.type === "choice") return setting.values.includes(value);
  return value >= setting.min && value <= setting.max && (!setting.integer || Number.isInteger(value));
}

/** Keeps `true`/`false` when the file already writes the setting that way. */
function formatValue(value: CfgValue, previous?: string): string {
  if (typeof value === "boolean") {
    return /^(true|false)$/i.test(previous ?? "") ? String(value) : String(Number(value));
  }
  return String(Number(value.toFixed(6)));
}

function assertReadable(bytes: Uint8Array): void {
  if (bytes.length > CFG_MAX_BYTES) throw new CfgError("tooLarge");
  if ((bytes[0] === 0xff && bytes[1] === 0xfe) || (bytes[0] === 0xfe && bytes[1] === 0xff)) throw new CfgError("utf16");
  if (bytes.includes(0)) throw new CfgError("binary");
}

export function defaultValues(settings: readonly CfgSetting[]): CfgValues {
  return Object.fromEntries(settings.map((s) => [s.name, s.default]));
}

/** Throws `CfgError` for files we refuse to touch. */
export function readCfg(bytes: Uint8Array, settings: readonly CfgSetting[]): CfgImport {
  assertReadable(bytes);
  const { effective, notices, otherLines } = analyze(decode(bytes), settings);
  const values = defaultValues(settings);
  const read: CfgRead[] = [];
  for (const setting of settings) {
    const raw = effective.get(setting.name)?.value.text;
    if (raw === undefined) continue;
    const value = parseValue(setting, raw);
    if (value === null) continue;
    values[setting.name] = value;
    read.push({ name: setting.name, value, raw });
  }
  const missing = settings.filter((s) => !effective.has(s.name)).map((s) => s.name);
  return { bytes, values, read, missing, otherLines, notices };
}

function mainEol(lines: Line[]): string {
  const count = new Map<string, number>();
  for (const { eol } of lines) if (eol) count.set(eol, (count.get(eol) ?? 0) + 1);
  return [...count].sort((a, b) => b[1] - a[1])[0]?.[0] ?? "\r\n";
}

/** Adds `added` to the FreeBoost block, creating it at the end of the file only if there is none. */
function addToBlock(text: string, added: string[]): string {
  const lines = parseLines(text);
  const eol = mainEol(lines);
  const is = (line: Line, marker: string) => text.slice(line.start, line.end).trim() === marker;
  const begin = lines.map((l) => is(l, BLOCK_BEGIN)).lastIndexOf(true);
  const end = begin < 0 ? undefined : lines.slice(begin + 1).find((l) => is(l, BLOCK_END));
  const body = added.map((line) => line + eol).join("");
  if (end) return text.slice(0, end.start) + body + text.slice(end.start);

  // A file that ends without a line break keeps ending without one.
  const open = lines.length > 0 && lines[lines.length - 1].eol === "";
  // A block whose end line was removed is closed again instead of getting a second header.
  const block = [...(begin < 0 ? [BLOCK_BEGIN] : []), ...added, BLOCK_END].join(eol);
  return text + (open ? eol + block : block + eol);
}

/**
 * With a file: its bytes plus what the person changed from what the screen showed right after the import
 * (the file's value, else the default). An explicitly set default also replaces an unreadable value.
 * Without a file: every setting of the screen, so the CFG gives exactly what the preview shows.
 */
export function exportCfg(
  source: CfgImport | null,
  settings: readonly CfgSetting[],
  values: CfgValues,
  touched?: ReadonlySet<string>,
): CfgExport {
  let text = decode(source?.bytes ?? new Uint8Array());
  const initial = source?.values ?? defaultValues(settings);
  const { effective } = analyze(text, settings);
  const unreadable = new Set(
    source?.notices.flatMap((notice) => (notice.kind === "invalidValue" ? [notice.name] : [])),
  );
  for (const { name } of source?.read ?? []) unreadable.delete(name);
  const changed: CfgChange[] = [];
  const added: CfgChange[] = [];
  const edits: { start: number; end: number; text: string }[] = [];
  const blockLines: string[] = [];

  for (const setting of settings) {
    const value = values[setting.name] ?? initial[setting.name];
    const found = effective.get(setting.name);
    // A confirmed viewmodel value needs a command when the preview got it from a default or a preset.
    const implicit = setting.type === "number" && setting.preset && (!found || found.insertAfter !== undefined);
    if (
      source &&
      value === initial[setting.name] &&
      !(touched?.has(setting.name) && (unreadable.has(setting.name) || implicit))
    )
      continue;
    if (!isValid(setting, value)) throw new CfgError("invalidValue");
    const after = formatValue(value, found?.value.text);
    if (found && found.insertAfter === undefined) {
      edits.push({ start: found.value.start, end: found.value.end, text: after });
      changed.push({ name: setting.name, before: displayText(found.value.text), after });
    } else {
      added.push({ name: setting.name, before: null, after });
      const command = `${setting.name} "${after}"`;
      const position = found?.insertAfter;
      if (position === undefined) blockLines.push(command);
      else edits.push({ start: position, end: position, text: `; ${command}` });
    }
  }

  // From the end, so the earlier positions stay valid.
  for (const edit of edits.sort((a, b) => b.start - a.start))
    text = text.slice(0, edit.start) + edit.text + text.slice(edit.end);
  if (blockLines.length > 0) text = addToBlock(text, blockLines);

  return { bytes: encode(text), changed, added, notices: analyze(text, settings).notices };
}

/** `minhacfg.cfg` -> `minhacfg-freeboost.cfg` -> `minhacfg-freeboost-2.cfg`: never the original's own name. */
export function suggestedCfgName(original?: string): string {
  const stem = original?.replace(/\.cfg$/i, "");
  if (!stem) return "freeboost.cfg";
  const previous = /^(.*-freeboost)(?:-(\d+))?$/i.exec(stem);
  if (previous) return `${previous[1]}-${Number(previous[2] ?? 1) + 1}.cfg`;
  return `${stem}-freeboost.cfg`;
}
