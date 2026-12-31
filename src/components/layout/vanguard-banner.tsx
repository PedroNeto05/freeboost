import { X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { isGateBlocked, useAntiCheatGate } from "@/stores/anticheat-gate";
import { CONTENT_COLUMN } from "./page-shell";

/** Aviso discreto quando o Riot Vanguard está aberto (nunca bloqueia; dispensável nesta sessão). */
export function VanguardBanner() {
  const { t } = useTranslation("layout");
  const gate = useAntiCheatGate((s) => s.gate);
  const dismissed = useAntiCheatGate((s) => s.vanguardDismissed);
  const dismiss = useAntiCheatGate((s) => s.dismissVanguard);

  if (!gate.vanguard || dismissed || isGateBlocked(gate)) return null;

  return (
    <div role="status" className="shrink-0 border-y bg-warning/[0.05]">
      <div className={cn(CONTENT_COLUMN, "py-2.5")}>
        <div className="flex items-center gap-3">
          <span className="size-1.5 shrink-0 rounded-full bg-warning" aria-hidden />
          <p className="min-w-0 flex-1 text-sm text-foreground">{t("vanguard.notice")}</p>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t("vanguard.dismiss")}
            onClick={dismiss}
            className="shrink-0 text-muted-foreground hover:text-foreground"
          >
            <X className="size-4" />
          </Button>
        </div>
      </div>
    </div>
  );
}
