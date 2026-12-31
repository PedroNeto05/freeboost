import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { Crosshair } from "lucide-react";
import { ErrorState } from "@/components/layout/query-states";
import { Cs2BenchSection } from "@/components/games/cs2-bench-section";
import { Cs2LaunchOptionsSection } from "@/components/games/cs2-launch-options-section";
import { GameProfileSection, GameTipsSection } from "@/components/games/game-row";
import { Cs2Setup } from "@/components/games/cs2-setup";
import { GraphicsDriverSection } from "@/components/games/graphics-driver-section";
import { RecheckButton } from "@/components/games/recheck-button";
import { InGameSettingsSection, InputLatencySection } from "@/components/games/input-latency-section";
import { PowerPrioritySection } from "@/components/games/power-priority-section";
import { PageShell } from "@/components/layout/page-shell";
import { useProfilePanel } from "@/components/profiles/use-profile-panel";
import { Badge } from "@/components/ui/badge";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useMediaQuery } from "@/hooks/use-media-query";
import { CS2_ID, GENERIC_PROFILE_ID } from "@/lib/games";
import { invalidate, queries } from "@/lib/queries";
import { doneTweakIds, isProfileActive } from "@/lib/tweak-meta";
import { cn } from "@/lib/utils";
import { useNavigation, type Cs2Tab } from "@/stores/navigation";

const CS2_PROFILE_ID = "cs2-competitive";

/** Uma aba por assunto; um assunto novo entra aqui e ganha o seu `TabsContent`. */
const TABS: Cs2Tab[] = ["video", "windows", "latency", "inGame", "setup"];

/** Janela em que a área de importar CFG cabe ao lado das abas, sem gastar altura da prévia. */
const WIDE_IMPORT_QUERY = "(width >= 1200px)";

/** Perfis de vídeo e benchmark, ou o aviso de que o CS2 não está instalado. */
function VideoTab() {
  const { t } = useTranslation(["games", "cs2bench"]);
  const statusQuery = useQuery(queries.cs2bench);
  const status = statusQuery.data;

  // Sem resposta ainda, não afirma nada sobre o PC.
  if (!status) {
    return statusQuery.isError ? (
      <ErrorState error={statusQuery.error} onRetry={() => void statusQuery.refetch()} />
    ) : null;
  }
  if (status.installed) return <Cs2BenchSection />;

  return (
    <Empty className="border">
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <Crosshair />
        </EmptyMedia>
        <EmptyTitle>{t("cs2.notInstalled.title")}</EmptyTitle>
        <EmptyDescription>{t("cs2.notInstalled.description")}</EmptyDescription>
      </EmptyHeader>
      <EmptyContent>
        <RecheckButton onRecheck={() => invalidate("cs2bench", "games")} />
      </EmptyContent>
    </Empty>
  );
}

export default function Cs2Page() {
  const { t } = useTranslation(["games", "layout"]);
  const { data: games } = useQuery(queries.games);
  const profilesQuery = useQuery(queries.profiles);
  const profiles = profilesQuery.data;
  const { data: tweaks } = useQuery(queries.tweaks);
  const tab = useNavigation((s) => s.cs2Tab);
  const setTab = useNavigation((s) => s.setCs2Tab);

  const { openProfile, panel } = useProfilePanel();

  const done = useMemo(() => doneTweakIds(tweaks), [tweaks]);
  const profileId = games?.find((g) => g.id === CS2_ID)?.profileId ?? CS2_PROFILE_ID;
  const profile = profiles?.find((p) => p.id === profileId) ?? profiles?.find((p) => p.id === GENERIC_PROFILE_ID);
  const isSetup = tab === "setup";
  const wide = useMediaQuery(WIDE_IMPORT_QUERY);
  const [importSlot, setImportSlot] = useState<HTMLElement | null>(null);

  return (
    <PageShell
      title={t("layout:nav.cs2")}
      fillHeight={isSetup}
      // A aba da prévia usa a janela toda (até um limite) e aperta o que vem antes dela.
      className={cn(isSetup && "max-w-[130rem] gap-1.5 px-4 pt-2 pb-4")}
    >
      <Tabs
        value={tab}
        onValueChange={(value) => setTab(value as Cs2Tab)}
        className={isSetup ? "flex-1 gap-1.5" : "gap-8"}
      >
        {/* Alinhadas ao topo: a área ao lado pode ser um pouco mais alta sem tirar as abas do lugar. */}
        <div data-testid="cs2-tab-row" className="flex shrink-0 items-start gap-3">
          <TabsList className="h-auto! max-w-full flex-wrap justify-start">
            {TABS.map((value) => (
              <TabsTrigger key={value} value={value} className="h-10 flex-none px-4">
                {t(`cs2.tabs.${value}`)}
                {value === "setup" && (
                  <>
                    {" "}
                    {/* As letras da fonte ficam 1 px acima do meio da etiqueta. */}
                    <Badge className="pt-[3px] pb-px">{t("cs2.experimental")}</Badge>
                  </>
                )}
              </TabsTrigger>
            ))}
          </TabsList>
          {isSetup && wide && <div ref={setImportSlot} className="@container/import min-w-0 flex-1" />}
        </div>

        {/* Sempre montada: as escolhas ainda não aplicadas continuam ao trocar de aba. */}
        <TabsContent
          value="video"
          forceMount
          hidden={tab !== "video"}
          className={cn("flex flex-col gap-8", tab !== "video" && "hidden")}
        >
          <VideoTab />
        </TabsContent>

        <TabsContent value="windows" className="flex flex-col gap-8">
          <GameProfileSection
            title={t("cs2.windowsTitle")}
            profile={profile}
            optimized={profile ? isProfileActive(profile, done) : false}
            failed={profiles === undefined && profilesQuery.isError}
            error={profilesQuery.error}
            onRetry={() => void profilesQuery.refetch()}
            onOptimize={openProfile}
          >
            <PowerPrioritySection tweaks={tweaks} onReview={openProfile} game="cs2" />
          </GameProfileSection>
        </TabsContent>

        {/* Os mesmos componentes e consultas da tela de Jogos: quem só joga CS2 não precisa passar por lá. */}
        <TabsContent value="latency" className="flex flex-col gap-8">
          <InputLatencySection tweaks={tweaks} onReview={openProfile} />
          <InGameSettingsSection game="cs2" />
          <GraphicsDriverSection />
        </TabsContent>

        <TabsContent value="inGame" className="flex flex-col gap-8">
          <Cs2LaunchOptionsSection />
          <GameTipsSection gameId="cs2" />
        </TabsContent>

        {/* Só montada quando aberta: as imagens e o WebGL são carregados e soltos com a aba. */}
        <TabsContent value="setup" className="flex flex-col">
          <Cs2Setup importSlot={wide ? importSlot : undefined} />
        </TabsContent>
      </Tabs>

      {panel}
    </PageShell>
  );
}
