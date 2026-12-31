import { memo } from "react";
import { useTranslation } from "react-i18next";
import { ArrowRight, ChevronDown, TriangleAlert } from "lucide-react";
import { Note } from "@/components/layout/note";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import type { HardwareCheck } from "@/lib/types";
import { cn } from "@/lib/utils";
import { impactKey, STATUS_META } from "./hardware-meta";
import { RefreshRateButtons } from "./refresh-rate";

/** "2400 MT/s → 3200 MT/s" (ou só o valor atual). */
function ValueChange({ check }: { check: HardwareCheck }) {
  const { t } = useTranslation("hardware");
  const { current, recommended, status } = check;
  if (!current && !recommended) return null;
  return (
    <p className="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-sm font-medium tabular-nums">
      {current ? (
        <span className={cn(status === "improve" ? "font-medium text-warning" : "text-foreground")}>{current}</span>
      ) : null}
      {current && recommended ? (
        <ArrowRight className="size-3.5 text-muted-foreground" aria-label={t("check.changesTo")} />
      ) : null}
      {recommended ? <span className="text-foreground">{recommended}</span> : null}
    </p>
  );
}

/**
 * Uma verificação de hardware: status, título, valor atual → recomendado, resumo e
 * "Como fazer" expansível com o passo a passo. Memoizado (o objeto só muda ao reanalisar).
 */
export const CheckRow = memo(function CheckRow({ check }: { check: HardwareCheck }) {
  const { t } = useTranslation("hardware");
  const meta = STATUS_META[check.status];
  const statusLabel = t(`status.${check.status}`);
  const Icon = meta.icon;
  const isTip = check.status === "tip";
  const showImpact = check.status === "improve" || check.status === "unknown" || isTip;
  const hasDetails = check.steps.length > 0 || check.warning !== null;

  return (
    <Collapsible className="group/check">
      <div className="flex items-start gap-3 px-4 py-3.5">
        <Icon className={cn("mt-0.5 size-[18px] shrink-0", meta.className)} aria-label={statusLabel} />
        <div className="min-w-0 flex-1">
          <h3 className={"text-sm font-medium leading-snug"}>{check.title}</h3>
          <ValueChange check={check} />
          {check.refreshActions?.length ? (
            <div className="mt-2">
              <RefreshRateButtons actions={check.refreshActions} />
            </div>
          ) : null}
          <p className={"mt-1 text-sm text-pretty text-muted-foreground"}>{check.summary}</p>
          <p className="mt-1.5 text-xs text-muted-foreground">
            {statusLabel}
            {" · "}
            {t(`location.${check.location}`)}
            {showImpact ? ` · ${t(impactKey(check))}` : null}
          </p>
        </div>
        {hasDetails ? (
          <CollapsibleTrigger asChild>
            <Button
              variant="ghost"
              size="lg"
              className="-mr-2 shrink-0 text-[15px] text-muted-foreground hover:text-foreground"
            >
              {t("check.howTo")}
              <ChevronDown className="size-5 transition-transform duration-200 group-data-[state=open]/check:rotate-180" />
            </Button>
          </CollapsibleTrigger>
        ) : null}
      </div>
      {hasDetails ? (
        <CollapsibleContent>
          <div className="flex flex-col gap-3 pr-4 pb-4 pl-[2.875rem]">
            {check.steps.length > 0 ? (
              <ol className="flex list-decimal flex-col gap-1.5 pl-5 text-sm leading-relaxed text-foreground marker:text-muted-foreground">
                {check.steps.map((step, i) => (
                  <li key={i} className="pl-1 text-pretty">
                    {step}
                  </li>
                ))}
              </ol>
            ) : null}
            {check.warning ? (
              <Note tone="warning" icon={TriangleAlert}>
                {check.warning}
              </Note>
            ) : null}
          </div>
        </CollapsibleContent>
      ) : null}
    </Collapsible>
  );
});
