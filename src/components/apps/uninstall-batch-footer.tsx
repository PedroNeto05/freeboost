import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { Trans, useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import { formatBytes, formatNumber } from "@/lib/format";
import { queries } from "@/lib/queries";
import type { InstalledProgram } from "@/lib/types";
import { useLeftoversStore } from "@/stores/leftovers";
import { canStartBatch, isSelectable, useUninstallBatch } from "@/stores/uninstall-batch";

const NONE: InstalledProgram[] = [];

/** Os marcados que ainda estão na lista, na ordem em que foram marcados. */
export function useSelectedPrograms(): InstalledProgram[] {
  const programs = useQuery(queries.programs).data?.programs;
  const selected = useUninstallBatch((s) => s.selected);
  return useMemo(() => {
    if (!programs || selected.size === 0) return NONE;
    const byId = new Map(programs.filter(isSelectable).map((p) => [p.id, p]));
    return [...selected].flatMap((id) => byId.get(id) ?? []);
  }, [programs, selected]);
}

/** Rodapé fixo da aba Programas. A tela só o monta com algo marcado. */
export function UninstallBatchFooter({ programs }: { programs: readonly InstalledProgram[] }) {
  const { t } = useTranslation("apps");
  const clearSelection = useUninstallBatch((s) => s.clearSelection);
  const leftoversIdle = useLeftoversStore((s) => s.phase === "idle");
  const free = useUninstallBatch((s) => canStartBatch(s, leftoversIdle));
  const single = useUninstallBatch((s) => s.single);
  const automaticSingle = useUninstallBatch((s) => s.automaticSingle);
  const size = programs.reduce((sum, p) => sum + (p.sizeBytes ?? 0), 0);
  const blocked =
    programs.length > 1 ? !free : automaticSingle != null || single.has(programs[0]?.id) || !leftoversIdle;

  return (
    <>
      <div className="min-w-0 text-sm text-muted-foreground">
        <p>
          <Trans
            t={t}
            i18nKey="programs.batch.selected"
            count={programs.length}
            values={{ selected: formatNumber(programs.length) }}
            components={{ num: <span className="font-semibold text-foreground tabular-nums" /> }}
          />
          {size > 0 ? <span className="tabular-nums"> · {formatBytes(size)}</span> : null}
        </p>
        {blocked && single.size > 0 ? <p className="text-xs">{t("programs.batch.busy")}</p> : null}
      </div>
      <div className="flex shrink-0 items-center gap-2">
        <Button size="lg" variant="ghost" onClick={clearSelection}>
          {t("programs.batch.clear")}
        </Button>
        <Button
          size="lg"
          variant="destructive"
          className="px-4"
          disabled={blocked}
          onClick={() => useUninstallBatch.setState({ confirming: true })}
        >
          {t("programs.uninstall")}
        </Button>
      </div>
    </>
  );
}
