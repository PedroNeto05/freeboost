import { CircleAlert, CircleCheck, CircleHelp, Lightbulb, type LucideIcon } from "lucide-react";
import { IMPACT_KEY } from "@/lib/impact";
import type { CheckStatus, HardwareCategory, HardwareCheck } from "@/lib/types";

/** Ícone e cor de cada status. O rótulo vem de `t(\`status.${status}\`)` (namespace `hardware`). */
export const STATUS_META: Record<CheckStatus, { icon: LucideIcon; className: string }> = {
  improve: { icon: CircleAlert, className: "text-warning" },
  unknown: { icon: CircleHelp, className: "text-muted-foreground" },
  ok: { icon: CircleCheck, className: "text-success" },
  tip: { icon: Lightbulb, className: "text-muted-foreground" },
};

/**
 * Chave (namespace `hardware`) do rótulo de importância do item. Os de segurança (Secure Boot, TPM,
 * Isolamento do Núcleo, UEFI) não dão FPS: o que pesa é o anti-cheat (FACEIT/Vanguard) exigir.
 */
export function impactKey(check: Pick<HardwareCheck, "category" | "impact">) {
  return check.category === "security" ? ("impact.antiCheat" as const) : IMPACT_KEY[check.impact];
}

/** Ordem de exibição das categorias. O nome vem de `t(\`category.${id}\`)` (namespace `hardware`). */
export const CATEGORIES: readonly HardwareCategory[] = [
  "memory",
  "cpu",
  "gpu",
  "display",
  "storage",
  "bios",
  "security",
];
