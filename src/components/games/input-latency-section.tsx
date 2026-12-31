import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { gpuFamily } from "@/components/games/graphics-driver-settings";
import { RefreshRateButtons } from "@/components/hardware/refresh-rate";
import { Note } from "@/components/layout/note";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { Button } from "@/components/ui/button";
import { queries } from "@/lib/queries";
import type { TweakInfo, TweakProfile } from "@/lib/types";
import { useNavigation } from "@/stores/navigation";

const WINDOWED_OPTIMIZATIONS = "windowed-optimizations";
const WINDOWS_11_22H2_BUILD = 22621;

interface InputLatencySectionProps {
  tweaks: TweakInfo[] | undefined;
  onReview: (profile: TweakProfile) => void;
}

export function InputLatencySection({ tweaks, onReview }: InputLatencySectionProps) {
  const { t } = useTranslation(["games", "common", "layout"]);
  const { data: hardware } = useQuery({ ...queries.hardware, retryOnMount: false });
  const { data: system } = useQuery({ ...queries.systemInfo, enabled: false });
  const setPage = useNavigation((state) => state.setPage);
  const displays = hardware?.checks.filter((check) => check.id.startsWith("display-refresh-") && check.current) ?? [];
  // system.rs returns a display version followed by the Windows build, with an optional revision.
  const build = Number(system?.osVersion.match(/(?:^|\bbuild\s+)(\d+)(?:[.)]|$)/)?.[1]);
  const supportsWindowedOptimization = build >= WINDOWS_11_22H2_BUILD;
  // Antes de saber a versão do Windows, não afirma que este PC não suporta.
  const unsupportedWindows = system !== undefined && !supportsWindowedOptimization;
  const windowed = tweaks?.find((tweak) => tweak.id === WINDOWED_OPTIMIZATIONS);
  const windowedName = t("latency.windowed.title");
  const windowedDescription = t("latency.windowed.description");

  return (
    <Section
      title={t("latency.title")}
      actions={
        <Button variant="outline" onClick={() => setPage("hardware")}>
          {t("layout:nav.hardware")}
        </Button>
      }
    >
      {displays.length > 0 ? (
        displays.map((display) => (
          <SettingsRow
            key={display.id}
            title={display.title}
            control={
              display.refreshActions?.length ? <RefreshRateButtons actions={display.refreshActions} /> : undefined
            }
            description={
              display.recommended
                ? t("latency.display.recommended", { current: display.current, recommended: display.recommended })
                : t("latency.display.current", { current: display.current })
            }
          />
        ))
      ) : (
        <SettingsRow title={t("latency.display.title")} description={t("latency.display.manual")} />
      )}

      <SettingsRow
        title={windowedName}
        description={unsupportedWindows ? t("latency.windowed.requiresVersion") : windowedDescription}
        className="[&_[data-slot=item-description]]:line-clamp-none"
        extra={supportsWindowedOptimization && windowed?.locked ? windowed.locked : undefined}
        meta={
          supportsWindowedOptimization && windowed?.applied === true ? (
            <span className="font-medium text-success">{t("common:status.enabled")}</span>
          ) : undefined
        }
        control={
          supportsWindowedOptimization && windowed?.kind === "toggle" && !windowed.applied && !windowed.locked ? (
            <Button
              variant="outline"
              onClick={() =>
                onReview({
                  id: "games-windowed-optimizations",
                  name: windowedName,
                  description: windowedDescription,
                  category: "game",
                  icon: "gamepad-2",
                  enable: [WINDOWED_OPTIMIZATIONS],
                  actions: [],
                })
              }
            >
              {t("latency.windowed.review")}
            </Button>
          ) : undefined
        }
      />
    </Section>
  );
}

/** Recomendações aplicadas nas configurações do próprio jogo (Reflex e V-Sync). */
export function InGameSettingsSection({ game }: { game?: "cs2" }) {
  const { t } = useTranslation("games");
  const cs2 = game === "cs2";
  const { data: system } = useQuery({ ...queries.systemInfo, enabled: false });
  const { data: status } = useQuery({ ...queries.cs2bench, enabled: false });
  const vendor = status?.gpuVendor;
  const cards = system?.gpuNames ?? [];
  const nvidiaCards = cards.filter((name) => /\b(nvidia|geforce|quadro)\b/i.test(name));
  const amdCards = cards.filter((name) => /\b(amd|radeon)\b/i.test(name));
  const reflex = vendor === "nvidia" || (!vendor && nvidiaCards.length > 0);
  const antiLag = vendor === "amd" || (!vendor && amdCards.length > 0);
  // Só a família conhecida como antiga fica sem a opção; placa não identificada mantém o texto condicional.
  const noReflex = cs2 && reflex && gpuFamily("nvidia", nvidiaCards) === "older";
  const noAntiLag = antiLag && gpuFamily("amd", amdCards) === "older";
  const reflexValue =
    vendor === "nvidia" && !noReflex
      ? status?.profiles.flatMap((profile) => profile.settings).find((setting) => setting.nvidiaOnly)?.currentValueLabel
      : null;
  return (
    <Section title={cs2 ? t("cs2.latency.title") : t("inGame.title")}>
      {/* Num só bloco, para a nota da placa no limite ficar junto das opções a que se refere. */}
      {(!cs2 || reflex || antiLag) && (
        <div>
          {(!cs2 || reflex) && (
            <SettingsRow
              title={t("latency.reflex.title")}
              description={
                noReflex
                  ? t("cs2.latency.reflexMissing")
                  : cs2
                    ? t("cs2.latency.reflex")
                    : t("latency.reflex.description")
              }
              meta={cs2 && !noReflex ? (reflexValue ?? undefined) : undefined}
              className="[&_[data-slot=item-description]]:line-clamp-none"
            />
          )}
          {cs2 && antiLag && (
            <SettingsRow
              title={t("cs2.latency.antiLag.title")}
              description={t(noAntiLag ? "cs2.latency.antiLag.missing" : "cs2.latency.antiLag.description")}
              className="[&_[data-slot=item-description]]:line-clamp-none"
            />
          )}
          {cs2 && ((reflex && !noReflex) || (antiLag && !noAntiLag)) && (
            <Note className="rounded-none">{t("cs2.latency.gpuLimit")}</Note>
          )}
        </div>
      )}
      <SettingsRow
        title={t("latency.vsync.title")}
        description={cs2 ? t("cs2.latency.vsync") : t("latency.vsync.description")}
        className="[&_[data-slot=item-description]]:line-clamp-none"
      />
    </Section>
  );
}
