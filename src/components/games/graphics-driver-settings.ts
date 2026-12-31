import type { GpuSettingReading, GpuSettingsScope, GpuVendor } from "@/lib/types";
import type translations from "@/locales/en/graphicsDriver.json";

type Setting = keyof typeof translations.setting;
type Value = keyof typeof translations.value;
type Evidence = keyof typeof translations.evidence;
type Path = keyof typeof translations.path;

type Recommendation = {
  id: Setting;
  recommended: Value;
  evidence: Evidence;
  compare?: boolean;
  path?: Path;
  /** Variant of `setting.<id>.reason` for cards without the in-game feature, or not identified. */
  reason?: "reasonOlder" | "reasonUnknown";
};

/** newer: has the in-game feature (Anti-Lag 2 on RDNA, Reflex on GTX 900 and later). */
export type GpuFamily = "newer" | "older" | "unknown";

// Matched against the adapter name. A name matching neither list stays unknown.
const families: Record<GpuVendor, Record<"newer" | "older", RegExp[]>> = {
  amd: {
    newer: [
      /\bRX\s*[5679]\d{3}(?!\d)/i,
      /\bRadeon\b.*\b(610M|660M|680M|740M|760M|780M|840M|860M|880M|890M|80[56]0S)\b/i,
    ],
    older: [/\bRX\s*[45]\d{2}(?!\d)/i, /\bVega\b/i, /\bRadeon\s+VII\b/i, /\bRadeon\b.*\b(R[579]|HD)\b/i],
  },
  nvidia: {
    newer: [/\bRTX\b/i, /\bGTX\s*(9\d{2}|10\d{2}|16\d{2})(?!\d)/i, /\bGT\s*10[13]0\b/i],
    // GTX 745 and 750 are Maxwell, outside NVIDIA's "900 series and newer": left unknown.
    older: [/\bGTX\s*([456]\d{2}|7[6-9]\d)(?!\d)/i, /\bGT\s*([456]\d{2}|7[0-3]\d)(?!\d)/i],
  },
};

/** One family only when every adapter name agrees. */
export function gpuFamily(vendor: GpuVendor, names: readonly string[]): GpuFamily {
  const found = names.map(
    (name): GpuFamily =>
      (["newer", "older"] as const).find((family) => families[vendor][family].some((r) => r.test(name))) ?? "unknown",
  );
  const [first = "unknown"] = found;
  return found.every((family) => family === first) ? first : "unknown";
}

// The in-game features replace these driver switches, so the advice depends on the card.
const antiLagByFamily: Record<GpuFamily, Recommendation> = {
  newer: { id: "antiLag", recommended: "off", evidence: "documented", compare: true },
  older: { id: "antiLag", recommended: "yourChoice", evidence: "preference", reason: "reasonOlder" },
  unknown: { id: "antiLag", recommended: "dependsOnCard", evidence: "preference", reason: "reasonUnknown" },
};

const lowLatencyByFamily: Record<GpuFamily, Recommendation> = {
  newer: { id: "lowLatency", recommended: "off", evidence: "documented" },
  older: { id: "lowLatency", recommended: "onOrUltra", evidence: "documented", reason: "reasonOlder" },
  unknown: { id: "lowLatency", recommended: "dependsOnCard", evidence: "preference", reason: "reasonUnknown" },
};

const amdGraphics: Recommendation[] = [
  { id: "boost", recommended: "off", evidence: "preference" },
  { id: "chill", recommended: "off", evidence: "documented", compare: true },
  { id: "sharpening", recommended: "yourChoice", evidence: "preference" },
  { id: "enhancedSync", recommended: "off", evidence: "preference" },
  { id: "waitForRefresh", recommended: "offUnlessApp", evidence: "documented" },
  { id: "frameRateTarget", recommended: "off", evidence: "preference" },
  { id: "antiAliasing", recommended: "app", evidence: "documented" },
  { id: "anisotropic", recommended: "app", evidence: "documented" },
  { id: "tessellation", recommended: "app", evidence: "preference" },
];

const amdDisplay: Recommendation[] = [
  { id: "freeSync", recommended: "vrrOn", evidence: "documented" },
  { id: "gpuScaling", recommended: "yourChoice", evidence: "preference" },
  { id: "integerScaling", recommended: "off", evidence: "preference" },
  { id: "scalingMode", recommended: "aspectOrStretch", evidence: "preference" },
];

const nvidiaGraphics: Recommendation[] = [
  { id: "powerMode", recommended: "normal", evidence: "preference" },
  { id: "vsync", recommended: "syncChoice", evidence: "documented" },
  { id: "maxFrameRate", recommended: "off", evidence: "preference" },
  { id: "textureQuality", recommended: "quality", evidence: "preference" },
  { id: "threaded", recommended: "auto", evidence: "documented" },
];

const nvidiaShaderCache: Recommendation = { id: "shaderCache", recommended: "default", evidence: "documented" };

const nvidiaDisplay: Recommendation[] = [
  { id: "gSync", recommended: "vrrOn", evidence: "documented", path: "nvidiaGsync" },
  { id: "nvidiaScaling", recommended: "aspectOrStretch", evidence: "preference", path: "nvidiaScaling" },
];

export function recommendations(vendor: GpuVendor, scope: GpuSettingsScope, family: GpuFamily): Recommendation[] {
  if (scope === "display") return vendor === "amd" ? amdDisplay : nvidiaDisplay;
  if (vendor === "amd") return [antiLagByFamily[family], ...amdGraphics];
  const rows = [lowLatencyByFamily[family], ...nvidiaGraphics];
  return scope === "global"
    ? [
        ...rows,
        nvidiaShaderCache,
        { id: "gSyncMode", recommended: "vrrOn", evidence: "documented", path: "nvidiaGsync" },
      ]
    : rows;
}

export function groupPath(vendor: GpuVendor, scope: GpuSettingsScope): Path | undefined {
  if (vendor === "amd") return scope === "display" ? "amdDisplay" : "amdGlobal";
  if (scope === "display") return undefined;
  return scope === "cs2" ? "nvidiaCs2" : "nvidiaGlobal";
}

const toggle = { 0: "off", 1: "on" } as const;
const labels: Partial<Record<Setting, Readonly<Partial<Record<number, Value>>>>> = {
  antiLag: toggle,
  boost: toggle,
  chill: toggle,
  sharpening: toggle,
  enhancedSync: toggle,
  waitForRefresh: { 0: "alwaysOff", 1: "offUnlessApp", 2: "onUnlessApp", 3: "alwaysOn" },
  antiAliasing: { 0: "app", 1: "enhance", 2: "override" },
  anisotropic: { 0: "app", 1: "override" },
  tessellation: { 0: "amdOptimized", 1: "app", 2: "override" },
  freeSync: toggle,
  gpuScaling: toggle,
  integerScaling: toggle,
  scalingMode: { 0: "aspect", 1: "full", 2: "center" },
  powerMode: { 0: "adaptive", 1: "maxPower", 2: "driverControlled", 3: "consistent", 4: "minPower", 5: "normal" },
  vsync: {
    0x60925292: "app",
    0x08416747: "off",
    0x47814940: "on",
    0x32610244: "halfRefresh",
    0x71271021: "thirdRefresh",
    0x13245256: "quarterRefresh",
    0x18888888: "fast",
  },
  textureQuality: { 0xfffffff6: "highQuality", 0: "quality", 10: "performance", 20: "highPerformance" },
  threaded: { 0: "auto", 1: "on", 2: "off" },
  gSyncMode: { 0: "off", 1: "fullscreenOnly", 2: "fullscreenAndWindowed" },
};

export function currentValue(id: Setting, reading?: GpuSettingReading): { label: Value; number?: number } {
  if (!reading) return { label: "unknown" };
  if (reading.state !== "value") return { label: reading.state };
  const { raw } = reading;
  if (id === "frameRateTarget" || id === "maxFrameRate" || id === "shaderCache") {
    if (raw === 0) return { label: "off" };
    const max = id === "maxFrameRate" ? 1023 : 0x7fffffff;
    if (Number.isInteger(raw) && raw > 0 && raw <= max) {
      return { label: id === "shaderCache" ? "mb" : "fps", number: raw };
    }
  }
  return { label: labels[id]?.[raw] ?? "unknown" };
}

export function settingStatus(setting: Recommendation, current: Value) {
  if (current === "unknown" || current === "unsupported" || current === "apiError") return "manual";
  if (!setting.compare) return "preference";
  return setting.recommended === current ? "matches" : "improve";
}
