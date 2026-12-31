// Fixtures of Hardware & BIOS (src/lib/types.ts > Hardware & BIOS). Texts come translated from Rust: any text works.
import type { HardwareCheck, HardwareReport } from "@/lib/types";

/** A check that can be improved in the BIOS (XMP/EXPO), with steps per motherboard brand. */
export function hardwareCheck(overrides: Partial<HardwareCheck> = {}): HardwareCheck {
  return {
    id: "ram_xmp",
    category: "memory",
    title: "Memory profile (XMP/EXPO)",
    status: "improve",
    impact: "high",
    location: "bios",
    current: "2400 MT/s",
    recommended: "3200 MT/s",
    summary: "Your memory runs below its rated speed.",
    steps: ["ASUS: Ai Tweaker > Ai Overclock Tuner > XMP I", "MSI: OC > A-XMP > Profile 1"],
    warning: null,
    ...overrides,
  };
}

/** Already at the ideal value: no gain badge, nothing to do. */
export function okCheck(overrides: Partial<HardwareCheck> = {}): HardwareCheck {
  return hardwareCheck({
    id: "rebar",
    category: "gpu",
    title: "Resizable BAR",
    status: "ok",
    impact: "medium",
    current: "On",
    recommended: null,
    summary: "Resizable BAR is on.",
    steps: [],
    ...overrides,
  });
}

/** Could not be detected: the user checks it by hand. */
export function unknownCheck(overrides: Partial<HardwareCheck> = {}): HardwareCheck {
  return hardwareCheck({
    id: "refresh_rate",
    category: "display",
    title: "Monitor refresh rate",
    status: "unknown",
    impact: "medium",
    location: "windows",
    current: null,
    recommended: null,
    summary: "We couldn't read the monitor's refresh rate.",
    steps: ["Settings > System > Display > Advanced display"],
    ...overrides,
  });
}

/** Manual tip (does not count as a problem). */
export function tipCheck(overrides: Partial<HardwareCheck> = {}): HardwareCheck {
  return hardwareCheck({
    id: "fast_boot",
    category: "bios",
    title: "Fast Boot",
    status: "tip",
    impact: "none",
    current: null,
    recommended: null,
    summary: "Turning on Fast Boot makes the PC start faster.",
    steps: [],
    ...overrides,
  });
}

/** Security item (Secure Boot, TPM...): what matters is the anti-cheat, not FPS. */
export function securityCheck(overrides: Partial<HardwareCheck> = {}): HardwareCheck {
  return hardwareCheck({
    id: "secure_boot",
    category: "security",
    title: "Secure Boot",
    status: "improve",
    impact: "none",
    current: "Off",
    recommended: "On",
    summary: "FACEIT AC and Vanguard require Secure Boot.",
    steps: ["Boot > Secure Boot > Enabled"],
    warning: "Switch the disk to GPT before turning on Secure Boot.",
    ...overrides,
  });
}

export function hardwareReport(overrides: Partial<HardwareReport> = {}): HardwareReport {
  return {
    motherboard: "ASUS ROG STRIX B550-F",
    bios: "3607",
    checks: [hardwareCheck(), securityCheck(), unknownCheck(), okCheck(), tipCheck()],
    ...overrides,
  };
}
