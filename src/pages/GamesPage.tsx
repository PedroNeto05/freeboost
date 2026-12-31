import { useLayoutEffect, useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { ErrorState } from "@/components/layout/query-states";
import { GameProfileSection, GameRow } from "@/components/games/game-row";
import { InGameSettingsSection, InputLatencySection } from "@/components/games/input-latency-section";
import { PowerPrioritySection } from "@/components/games/power-priority-section";
import { PageShell } from "@/components/layout/page-shell";
import { Section } from "@/components/layout/section";
import { useProfilePanel } from "@/components/profiles/use-profile-panel";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { CS2_ID, GENERIC_PROFILE_ID } from "@/lib/games";
import { queries } from "@/lib/queries";
import { doneTweakIds, isProfileActive } from "@/lib/tweak-meta";
import type { Launcher, TweakProfile } from "@/lib/types";
import { useNavigation } from "@/stores/navigation";

/** Nomes próprios dos launchers (não se traduzem). */
const LAUNCHER_LABEL: Record<Launcher, string> = { steam: "Steam", epic: "Epic Games", riot: "Riot" };
const VALORANT_ID = "valorant";

type GameTab = "all" | "valorant";

export default function GamesPage() {
  const { t } = useTranslation(["games", "common"]);
  const gamesQuery = useQuery(queries.games);
  const games = gamesQuery.data;
  const profilesQuery = useQuery(queries.profiles);
  const profiles = profilesQuery.data;
  const { data: tweaks } = useQuery(queries.tweaks);

  const valorantGame = games?.find((g) => g.id === VALORANT_ID);
  const setPage = useNavigation((s) => s.setPage);

  const chosenTab = useNavigation((s) => s.tabs.games);
  const setTab = useNavigation((s) => s.setTab);
  // VALORANT desinstalado: a aba some e não volta escolhida sozinha numa reinstalação.
  useLayoutEffect(() => {
    if (chosenTab === "valorant" && !valorantGame) setTab("games", "all");
  }, [chosenTab, setTab, valorantGame]);

  const { openProfile, panel } = useProfilePanel();

  const done = useMemo(() => doneTweakIds(tweaks), [tweaks]);
  const isActive = (p: TweakProfile) => isProfileActive(p, done);

  const generic = profiles?.find((p) => p.id === GENERIC_PROFILE_ID);
  const profileFor = (id: string) => profiles?.find((p) => p.id === id) ?? generic;

  const valorantProfile = valorantGame ? profileFor(valorantGame.profileId) : undefined;
  const listedGames = (games ?? []).filter((g) => g.id !== VALORANT_ID);

  const profilesFailed = profiles === undefined && profilesQuery.isError;
  // Sem os jogos ou os perfis a lista fica sem linhas: mostra o erro com nova tentativa.
  const failed = [gamesQuery, profilesQuery].find((query) => query.data === undefined && query.isError);
  // O CS2 aparece mesmo sem os perfis: a linha só abre a tela dele.
  const hasRows = Boolean(generic) || listedGames.some((g) => g.id === CS2_ID || profileFor(g.profileId) !== undefined);

  const allGames = (
    <>
      <Section
        title={t("list.title")}
        description={games && listedGames.length === 0 ? t("list.none") : undefined}
        grouped={Boolean(failed || hasRows)}
      >
        {failed ? <ErrorState error={failed.error} onRetry={() => void failed.refetch()} /> : null}
        {listedGames.map((g) => {
          const profile = profileFor(g.profileId);
          const subtitle = profile
            ? t("list.subtitle", { launcher: LAUNCHER_LABEL[g.launcher], profile: profile.name })
            : LAUNCHER_LABEL[g.launcher];
          if (g.id === CS2_ID) {
            return (
              <GameRow
                key={g.id}
                name={g.name}
                subtitle={subtitle}
                optimized={profile ? isActive(profile) : false}
                actionLabel={t("common:actions.open")}
                onOptimize={() => setPage("cs2")}
              />
            );
          }
          if (!profile) return null;
          return (
            <GameRow
              key={g.id}
              name={g.name}
              subtitle={subtitle}
              optimized={isActive(profile)}
              onOptimize={() => openProfile(profile)}
            />
          );
        })}
        {generic ? (
          <GameRow
            name={t("list.anyGame")}
            subtitle={t("row.profile", { profile: generic.name })}
            optimized={isActive(generic)}
            onOptimize={() => openProfile(generic)}
          />
        ) : null}
      </Section>

      <PowerPrioritySection tweaks={tweaks} onReview={openProfile} />

      <InputLatencySection tweaks={tweaks} onReview={openProfile} />

      <InGameSettingsSection />
    </>
  );

  return (
    <PageShell title={t("title")}>
      {/* Só há abas quando algum jogo tem a sua: uma aba sozinha não escolhe nada. */}
      {valorantGame ? (
        <Tabs value={chosenTab} onValueChange={(value) => setTab("games", value as GameTab)} className="gap-8">
          <TabsList>
            <TabsTrigger value="all" className="px-4">
              {t("tabs.all")}
            </TabsTrigger>
            <TabsTrigger value="valorant" className="px-4">
              {valorantGame.name}
            </TabsTrigger>
          </TabsList>

          <TabsContent value="all" className="flex flex-col gap-8">
            {allGames}
          </TabsContent>

          <TabsContent value="valorant" className="flex flex-col gap-8">
            <GameProfileSection
              title={t("valorant.windowsTitle")}
              profile={valorantProfile}
              optimized={valorantProfile ? isActive(valorantProfile) : false}
              failed={profilesFailed}
              error={profilesQuery.error}
              onRetry={() => void profilesQuery.refetch()}
              onOptimize={openProfile}
            />

            <InGameSettingsSection />
          </TabsContent>
        </Tabs>
      ) : (
        allGames
      )}

      {panel}
    </PageShell>
  );
}
