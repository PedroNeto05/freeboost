import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { Button } from "@/components/ui/button";
import { BASE_TWEAK_IDS } from "@/lib/game-tips";
import { doneTweakIds, isProfileActive } from "@/lib/tweak-meta";
import type { TweakInfo, TweakProfile } from "@/lib/types";
import { cn } from "@/lib/utils";

interface PowerPrioritySectionProps {
  tweaks: TweakInfo[] | undefined;
  onReview: (profile: TweakProfile) => void;
  /** Na tela do CS2 os textos falam do CS2; na de Jogos, de qualquer jogo. */
  game?: "cs2";
}

/** Energia e prioridade: os itens do "FPS Boost" que valem para qualquer jogo. Some se nenhum deles existir. */
export function PowerPrioritySection({ tweaks, onReview, game }: PowerPrioritySectionProps) {
  const { t } = useTranslation(["games", "common"]);
  const done = useMemo(() => doneTweakIds(tweaks), [tweaks]);
  const profile = useMemo<TweakProfile>(
    () => ({
      id: "games-base",
      category: "game",
      icon: "zap",
      enable: [...BASE_TWEAK_IDS],
      actions: [],
      name: game === "cs2" ? t("cs2.base.profileName") : t("base.profileName"),
      description: "",
    }),
    [t, game],
  );
  const rows = BASE_TWEAK_IDS.map((id) => tweaks?.find((tw) => tw.id === id)).filter((tw) => tw !== undefined);
  if (rows.length === 0) return null;
  const active = isProfileActive(profile, done);

  const review = (
    <Button variant={active ? "outline" : "default"} onClick={() => onReview(profile)}>
      {active ? t("base.review") : t("base.activate")}
    </Button>
  );
  const items = rows.map((tw) => (
    <SettingsRow
      key={tw.id}
      title={tw.name}
      description={tw.description}
      meta={
        <span className={cn(tw.applied ? "font-medium text-success" : "text-muted-foreground")}>
          {tw.applied ? t("common:status.enabled") : t("common:status.disabled")}
        </span>
      }
    />
  ));

  if (game === "cs2") {
    return (
      <>
        <SettingsRow title={<h3>{t("base.title")}</h3>} control={review} />
        {items}
      </>
    );
  }

  return (
    <Section title={t("base.title")} actions={review}>
      {items}
    </Section>
  );
}
