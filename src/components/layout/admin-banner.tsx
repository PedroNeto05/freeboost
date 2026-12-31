import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { useRelaunchAsAdmin } from "@/hooks/use-relaunch-as-admin";
import { queries } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { CONTENT_COLUMN } from "./page-shell";

/** Linha discreta quando o app não está elevado (a maioria dos tweaks precisa de admin). */
export function AdminBanner() {
  const { t } = useTranslation("layout");
  const { data: isAdmin } = useQuery(queries.isAdmin);
  const relaunch = useRelaunchAsAdmin(t("admin.relaunchFailed"));

  if (isAdmin !== false) return null;

  return (
    <div role="status" className="shrink-0 border-y bg-warning/[0.05]">
      <div className={cn(CONTENT_COLUMN, "py-2.5")}>
        {/* A consulta mede a largura de verdade da coluna: a explicação só entra se couber numa linha. */}
        <div className="@container/admin">
          <div className="flex items-center gap-3">
            <span className="size-1.5 shrink-0 rounded-full bg-warning" aria-hidden />
            <p className="min-w-0 flex-1 text-sm text-muted-foreground">
              <span className="text-foreground">{t("admin.title")}</span>
              <span className="hidden @min-[52rem]/admin:inline"> {t("admin.detail")}</span>
            </p>
            <Button
              variant="outline"
              disabled={relaunch.isPending || relaunch.blocked}
              onClick={() => relaunch.mutate()}
            >
              {relaunch.isPending ? <Spinner /> : null}
              {t("admin.relaunch")}
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
