import { useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { ErrorState } from "@/components/layout/query-states";
import { PageShell } from "@/components/layout/page-shell";
import { Section, SettingsGroup } from "@/components/layout/section";
import { ProfileCard } from "@/components/profiles/profile-card";
import { useProfilePanel } from "@/components/profiles/use-profile-panel";
import { queries } from "@/lib/queries";
import type { ProfileCategory } from "@/lib/types";

/** Grupos na ordem da tela. */
const GROUPS: ProfileCategory[] = ["general", "game"];

export default function ProfilesPage() {
  const { t } = useTranslation("profiles");
  const profilesQuery = useQuery(queries.profiles);
  const { data: tweaks } = useQuery(queries.tweaks);
  const profiles = profilesQuery.data;

  const { openProfile, openId, panel } = useProfilePanel();

  const tweaksById = useMemo(() => (tweaks ? new Map(tweaks.map((tweak) => [tweak.id, tweak])) : undefined), [tweaks]);

  return (
    <PageShell title={t("title")}>
      {profiles ? (
        GROUPS.map((group) => {
          const list = profiles.filter((p) => p.category === group);
          if (list.length === 0) return null;
          return (
            <Section key={group} title={t(`groups.${group}.title`)} grouped={false}>
              <div className="@container">
                <div className="grid grid-cols-2 gap-3 @3xl:grid-cols-3">
                  {list.map((p) => (
                    <ProfileCard
                      key={p.id}
                      profile={p}
                      tweaks={tweaksById}
                      selected={openId === p.id}
                      onSelect={openProfile}
                    />
                  ))}
                </div>
              </div>
            </Section>
          );
        })
      ) : profilesQuery.isError ? (
        <SettingsGroup>
          <ErrorState error={profilesQuery.error} onRetry={() => void profilesQuery.refetch()} />
        </SettingsGroup>
      ) : (
        // Perfis ainda não chegaram: os grupos já aparecem (textos do app), os cartões entram depois.
        GROUPS.map((group) => (
          <Section key={group} title={t(`groups.${group}.title`)} grouped={false}>
            {null}
          </Section>
        ))
      )}

      {panel}
    </PageShell>
  );
}
