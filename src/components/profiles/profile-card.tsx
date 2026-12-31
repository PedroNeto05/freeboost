import { memo } from "react";
import {
  Cpu,
  Crosshair,
  Gauge,
  Laptop,
  Layers,
  type LucideIcon,
  Radio,
  Scale,
  Shield,
  Swords,
  Target,
  Zap,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { formatNumber } from "@/lib/format";
import type { TweakInfo, TweakProfile } from "@/lib/types";
import { cn } from "@/lib/utils";

/** Ícones possíveis dos perfis (nome kebab-case vindo do backend). Mapa explícito: sem importar todos os ícones. */
const PROFILE_ICONS: Record<string, LucideIcon> = {
  scale: Scale,
  gauge: Gauge,
  zap: Zap,
  shield: Shield,
  laptop: Laptop,
  crosshair: Crosshair,
  target: Target,
  swords: Swords,
  radio: Radio,
  cpu: Cpu,
};

interface ProfileCardProps {
  profile: TweakProfile;
  tweaks?: ReadonlyMap<string, TweakInfo>;
  selected: boolean;
  onSelect: (profile: TweakProfile) => void;
}

export const ProfileCard = memo(function ProfileCard({ profile, tweaks, selected, onSelect }: ProfileCardProps) {
  const { t } = useTranslation("profiles");
  const Icon = PROFILE_ICONS[profile.icon] ?? Layers;
  const applicable = profile.enable
    .map((id) => tweaks?.get(id))
    .filter((tweak) => tweak?.kind === "toggle" && !tweak.locked);
  const missing = applicable.filter((tweak) => tweak?.applied !== true).length;
  const tools = profile.actions.filter((id) => tweaks?.get(id)?.kind === "action").length;
  const complete = applicable.length > 0 && missing === 0;

  return (
    <button
      type="button"
      aria-haspopup="dialog"
      onClick={() => onSelect(profile)}
      className={cn(
        "group/profile flex min-h-32 min-w-0 flex-col gap-2 rounded-lg border border-control-border bg-card p-4 text-left wrap-anywhere transition-colors outline-none hover:bg-muted/40 focus-visible:ring-3 focus-visible:ring-ring",
        selected && "border-primary",
      )}
    >
      <div className="flex items-center justify-between gap-3">
        <Icon className="size-4 text-muted-foreground transition-colors group-hover/profile:text-foreground" />
        {complete ? (
          <span className="inline-flex items-center gap-1.5 text-[13px] font-medium text-primary">
            <span className="size-1.5 rounded-full bg-primary" aria-hidden />
            {t("card.complete")}
          </span>
        ) : null}
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <span className="text-sm font-medium">{profile.name}</span>
        <span className="text-sm text-muted-foreground">{profile.description}</span>
      </div>
      {missing > 0 || tools > 0 ? (
        <span className="text-xs text-muted-foreground tabular-nums">
          {[
            missing > 0
              ? t("card.remaining", {
                  count: missing,
                  missing: formatNumber(missing),
                  total: formatNumber(applicable.length),
                })
              : null,
            tools > 0 ? t("card.tools", { count: tools }) : null,
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
      ) : null}
    </button>
  );
});
