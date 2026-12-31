import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { BloatwareFooter, BloatwareTab, type BloatSelection, useBloatware } from "@/components/apps/bloatware-tab";
import { ProgramsTab } from "@/components/apps/programs-tab";
import { StartupTab } from "@/components/apps/startup-tab";
import { UninstallBatchFooter, useSelectedPrograms } from "@/components/apps/uninstall-batch-footer";
import { PageShell } from "@/components/layout/page-shell";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useVisitedTabs } from "@/hooks/use-visited-tabs";
import { queries } from "@/lib/queries";
import { useNavigation } from "@/stores/navigation";

type AppsTab = "programs" | "bloatware" | "startup";

export default function AppsPage() {
  const { t } = useTranslation("apps");
  const tab = useNavigation((s) => s.tabs.apps);
  const setTab = useNavigation((s) => s.setTab);
  const visitedTabs = useVisitedTabs(tab);
  // A seleção de bloatware fica aqui para sobreviver à troca de abas (null = recomendados).
  const [bloatSelection, setBloatSelection] = useState<BloatSelection>(null);
  const bloatware = useBloatware(bloatSelection, setBloatSelection);
  const startup = useQuery(queries.startup).data;
  const programs = useQuery(queries.programs).data?.programs;
  const selectedPrograms = useSelectedPrograms();
  let footer;
  if (tab === "bloatware") footer = <BloatwareFooter state={bloatware} />;
  else if (tab === "programs" && selectedPrograms.length > 0) {
    footer = <UninstallBatchFooter programs={selectedPrograms} />;
  }

  return (
    <TooltipProvider delayDuration={300}>
      <PageShell title={t("page.title")} footer={footer}>
        <Tabs value={tab} onValueChange={(value) => setTab("apps", value as AppsTab)} className="-mt-2 gap-4">
          <TabsList>
            <TabsTrigger value="programs" className="px-4">
              {t("tabs.programs")}
              <span className="text-xs font-normal text-muted-foreground tabular-nums">{programs?.length ?? ""}</span>
            </TabsTrigger>
            <TabsTrigger value="bloatware" className="px-4">
              {t("tabs.bloatware")}
              <span className="text-xs font-normal text-muted-foreground tabular-nums">
                {bloatware.apps?.length ?? ""}
              </span>
            </TabsTrigger>
            <TabsTrigger value="startup" className="px-4">
              {t("tabs.startup")}
              <span className="text-xs font-normal text-muted-foreground tabular-nums">{startup?.length ?? ""}</span>
            </TabsTrigger>
          </TabsList>
          <TabsContent value="programs" forceMount hidden={tab !== "programs"}>
            <ProgramsTab />
          </TabsContent>
          <TabsContent
            value="bloatware"
            forceMount={visitedTabs.has("bloatware") ? true : undefined}
            hidden={tab !== "bloatware"}
          >
            <BloatwareTab state={bloatware} />
          </TabsContent>
          <TabsContent
            value="startup"
            forceMount={visitedTabs.has("startup") ? true : undefined}
            hidden={tab !== "startup"}
          >
            <StartupTab />
          </TabsContent>
        </Tabs>
      </PageShell>
    </TooltipProvider>
  );
}
