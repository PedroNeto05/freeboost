import { memo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Copy } from "lucide-react";
import { toast } from "@/lib/toast";
import { ErrorState } from "@/components/layout/query-states";
import { CollapsibleHeader } from "@/components/layout/collapsible-header";
import { Section } from "@/components/layout/section";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent } from "@/components/ui/collapsible";
import { GAME_TIPS, hasTipWhy, type TipsGameId } from "@/lib/game-tips";
import i18n from "@/lib/i18n";
import { IMPACT_KEY } from "@/lib/impact";
import type { TweakProfile } from "@/lib/types";

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast.success(i18n.t("games:row.copied", { text }));
  } catch {
    toast.error(i18n.t("games:row.copyFailed"));
  }
}

interface GameRowProps {
  name: string;
  subtitle: string;
  /** Todos os ajustes do perfil já estão ligados. */
  optimized: boolean;
  onOptimize: () => void;
  /** Texto do botão quando ele faz outra coisa que não otimizar (o CS2 abre a própria tela). */
  actionLabel?: string;
}

/** Uma linha de jogo ou perfil recomendado, com estado Otimizado e botão Otimizar. */
export const GameRow = memo(function GameRow({ name, subtitle, optimized, onOptimize, actionLabel }: GameRowProps) {
  const { t } = useTranslation("games");
  return (
    <div data-slot="game-row" className="flex min-h-16 flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3">
      <div className="min-w-0 flex-1 basis-32 wrap-anywhere">
        <h3 className="text-sm leading-snug font-medium">{name}</h3>
        <p className="mt-0.5 text-sm text-muted-foreground">{subtitle}</p>
      </div>
      {optimized ? (
        <span className="inline-flex shrink-0 items-center gap-1.5 text-[13px] font-medium text-primary">
          <span className="size-1.5 rounded-full bg-primary" aria-hidden />
          {t("row.optimized")}
        </span>
      ) : null}
      <Button className="w-24 shrink-0" onClick={onOptimize}>
        {actionLabel ?? t("row.optimize")}
      </Button>
    </div>
  );
});

interface GameProfileSectionProps {
  title: string;
  profile: TweakProfile | undefined;
  optimized: boolean;
  failed: boolean;
  error: unknown;
  onRetry: () => void;
  onOptimize: (profile: TweakProfile) => void;
  children?: ReactNode;
}

/** Seção "Windows para <jogo>" da aba ou tela de um jogo, com erro e nova tentativa quando os perfis falham. */
export function GameProfileSection({
  title,
  profile,
  optimized,
  failed,
  error,
  onRetry,
  onOptimize,
  children,
}: GameProfileSectionProps) {
  const { t } = useTranslation("games");
  return (
    <Section title={title} grouped={Boolean(failed || profile || children)}>
      {failed ? (
        <ErrorState error={error} onRetry={onRetry} />
      ) : profile ? (
        <GameRow
          name={t("row.profile", { profile: profile.name })}
          subtitle={profile.description}
          optimized={optimized}
          onOptimize={() => onOptimize(profile)}
        />
      ) : null}
      {children}
    </Section>
  );
}

/** Dicas e comandos de console para aplicar dentro do jogo. */
export function GameTipsSection({ gameId }: { gameId: TipsGameId }) {
  const { t } = useTranslation("games");
  const tips = GAME_TIPS[gameId];
  return (
    <Section>
      <Collapsible>
        <h2>
          <CollapsibleHeader className="rounded-none">{t("row.tips")}</CollapsibleHeader>
        </h2>
        <CollapsibleContent className="flex flex-col gap-4 border-t px-4 py-4">
          <p className="text-sm leading-relaxed text-muted-foreground">
            {t("row.tipsIntro", { path: t(`tips.${gameId}.settingsPath`) })}
          </p>
          <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-6 gap-y-4 text-sm">
            {tips.settings.map((s) => {
              const settingName = t(`tips.${gameId}.settings.${s.id}.name`);
              return (
                <div key={s.id} className="contents">
                  <dt className="min-w-0">
                    <span className="font-medium">{settingName}</span>
                    {s.original !== settingName ? (
                      <span className="ml-2 text-[13px] text-muted-foreground">{s.original}</span>
                    ) : null}
                    {s.impact ? (
                      <Badge variant="outline" className="ml-2 align-middle font-normal text-muted-foreground">
                        {t(IMPACT_KEY[s.impact], { ns: "hardware" })}
                      </Badge>
                    ) : null}
                    {hasTipWhy(s) ? (
                      <span className="mt-1 block leading-relaxed text-muted-foreground">
                        {t(`tips.${gameId}.settings.${s.id}.why`)}
                      </span>
                    ) : null}
                  </dt>
                  <dd className="text-right font-medium">{t(`tips.${gameId}.settings.${s.id}.value`)}</dd>
                </div>
              );
            })}
          </dl>
          {tips.commands?.length ? (
            <div className="flex flex-col gap-4">
              <p className="text-sm leading-relaxed text-muted-foreground">{t(`tips.${gameId}.consoleHint`)}</p>
              {tips.commands.map((c) => (
                <div key={c.command} className="flex flex-wrap items-center gap-x-3 gap-y-2">
                  <code className="shrink-0 rounded bg-muted px-1.5 py-0.5 font-mono text-[13px] select-all">
                    {c.command}
                  </code>
                  <span className="min-w-0 flex-1 basis-56 text-sm leading-relaxed">
                    {t(`tips.${gameId}.commands.${c.id}`)}
                  </span>
                  <Button variant="outline" onClick={() => void copy(c.command)}>
                    <Copy />
                    {t("row.copy")}
                  </Button>
                </div>
              ))}
            </div>
          ) : null}
        </CollapsibleContent>
      </Collapsible>
    </Section>
  );
}
