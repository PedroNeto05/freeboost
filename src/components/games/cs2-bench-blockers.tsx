import { TriangleAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { RecheckButton } from "@/components/games/recheck-button";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import type { Cs2Blocker } from "@/lib/types";

const openMap = () =>
  api
    .cs2benchOpenMapPage()
    .catch((error: unknown) =>
      toast.error(i18n.t("cs2bench:blockers.openMapFailed"), { description: errorMessage(error) }),
    );

/** O que impede de começar, com as ações possíveis (rechecar sem polling, abrir o mapa na Steam). */
export function Blockers({ blockers }: { blockers: Cs2Blocker[] }) {
  const { t } = useTranslation("cs2bench");
  return (
    <div className="flex flex-col gap-3 px-4 py-4">
      <p className="flex items-center gap-2 text-sm font-medium text-warning">
        <TriangleAlert className="size-4" />
        {t("blockers.title")}
      </p>
      <ul className="flex flex-col gap-1.5 text-sm text-muted-foreground">
        {blockers.map((b) => (
          <li key={b.id}>{b.message}</li>
        ))}
      </ul>
      <div className="flex flex-wrap gap-2">
        <RecheckButton onRecheck={() => invalidate("cs2bench")} />
        {blockers.some((b) => b.id === "mapMissing") ? (
          <Button variant="outline" onClick={() => void openMap()}>
            {t("blockers.openMap")}
          </Button>
        ) : null}
      </div>
    </div>
  );
}
