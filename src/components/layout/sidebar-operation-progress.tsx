import { useTranslation } from "react-i18next";
import { Spinner } from "@/components/ui/spinner";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useSidebar } from "@/components/ui/sidebar";
import { formatNumber } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useNavigation } from "@/stores/navigation";
import { operationPercent, useOperationProgress } from "@/stores/operation-progress";
import { OperationBar } from "./operation-progress";

export function SidebarOperationProgress({ titleBar = false }: { titleBar?: boolean }) {
  const { t } = useTranslation(["layout", "common"]);
  const { isMobile, state, setOpenMobile } = useSidebar();
  const active = useOperationProgress((s) => s.active);
  const compact = titleBar || (!isMobile && state === "collapsed");
  const operations = [...active.values()].filter((operation) => operation.visible);
  if (!operations.length) return null;

  return (
    <section
      aria-label={t("operationProgress.title")}
      className={cn(
        "min-w-0",
        titleBar
          ? "mx-2 flex max-h-full items-center gap-1 overflow-x-auto py-0.5"
          : "flex max-h-[36svh] shrink-0 flex-col gap-1 overflow-y-auto border-t border-sidebar-border p-1.5",
      )}
    >
      {operations.map((operation) => {
        const { destination, label, update } = operation;
        const name = t(`common:progress.operations.${label}`);
        const percent = operationPercent(update);
        const value =
          percent === null
            ? t("operationProgress.indeterminate")
            : t("common:progress.percent", { value: formatNumber(Math.floor(percent)) });
        const navigate = () => {
          useNavigation.getState().goTo(destination);
          setOpenMobile(false);
        };
        const linkLabel = t("operationProgress.openTool", { name, value });

        return compact ? (
          <Tooltip key={operation.id}>
            <TooltipTrigger asChild>
              <button
                type="button"
                aria-label={linkLabel}
                onClick={navigate}
                className="flex h-7 min-w-8 shrink-0 items-center justify-center rounded-md bg-sidebar-accent px-0.5 text-xs font-medium text-sidebar-primary tabular-nums focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
              >
                {percent == null ? <Spinner aria-hidden="true" /> : value}
              </button>
            </TooltipTrigger>
            <TooltipContent
              side={titleBar ? "bottom" : "right"}
              className="w-48 border bg-popover text-popover-foreground"
            >
              <OperationBar operation={operation} showIndeterminate />
            </TooltipContent>
          </Tooltip>
        ) : (
          <div key={operation.id} className="relative shrink-0 rounded-md bg-sidebar-accent px-2">
            <OperationBar operation={operation} showIndeterminate />
            <button
              type="button"
              aria-label={linkLabel}
              onClick={navigate}
              className="absolute inset-0 cursor-pointer rounded-md hover:bg-sidebar-foreground/5 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
            />
          </div>
        );
      })}
    </section>
  );
}
