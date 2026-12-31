import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { PageShell } from "@/components/layout/page-shell";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { LANGUAGES, type Language } from "@/lib/i18n";
import { setLanguage, useLanguage } from "@/lib/language";
import { FALLBACK_VERSION, queries } from "@/lib/queries";
import { isTheme, THEMES, useSettings } from "@/stores/settings";
import { useUpdateBlockReason, useUpdater } from "@/stores/updater";

/** Chaves das preferências de segurança; título e descrição opcional em `settings:safety.<chave>`. */
const SAFETY_KEYS = ["autoRestorePoint", "confirmDangerous", "showDangerous"] as const;
type SafetyKey = (typeof SAFETY_KEYS)[number];

function SettingSwitchRow({ settingKey }: { settingKey: SafetyKey }) {
  const { t } = useTranslation(["settings", "common"]);
  const checked = useSettings((s) => s[settingKey]);
  const set = useSettings((s) => s.set);
  const id = `setting-${settingKey}`;
  const description = settingKey === "confirmDangerous" ? undefined : t(`safety.${settingKey}.description`);
  return (
    <SettingsRow
      htmlFor={id}
      title={t(`safety.${settingKey}.title`)}
      description={description}
      meta={checked ? t("common:status.enabled") : t("common:status.disabled")}
      control={<Switch id={id} checked={checked} onCheckedChange={(value) => set({ [settingKey]: value })} />}
    />
  );
}

function LanguageRow() {
  const { t } = useTranslation("settings");
  const language = useLanguage();
  const id = "setting-language";
  return (
    <SettingsRow
      htmlFor={id}
      title={t("language.title")}
      control={
        <Select value={language} onValueChange={(value) => void setLanguage(value as Language)}>
          <SelectTrigger id={id} className="w-48">
            <SelectValue />
          </SelectTrigger>
          <SelectContent align="end">
            {LANGUAGES.map((l) => (
              <SelectItem key={l.code} value={l.code} lang={l.code}>
                {l.nativeName}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      }
    />
  );
}

function ThemeRow() {
  const { t } = useTranslation("settings");
  const theme = useSettings((s) => s.theme);
  const set = useSettings((s) => s.set);
  const id = "setting-theme";
  return (
    <SettingsRow
      htmlFor={id}
      title={t("theme.title")}
      control={
        <Select value={theme} onValueChange={(value) => isTheme(value) && set({ theme: value })}>
          <SelectTrigger id={id} className="w-48">
            <SelectValue />
          </SelectTrigger>
          <SelectContent align="end">
            {THEMES.map((option) => (
              <SelectItem key={option} value={option}>
                {t(`theme.options.${option === "dark-green" ? "darkGreen" : option}`)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      }
    />
  );
}

function VersionRow() {
  const { t } = useTranslation(["settings", "common", "layout"]);
  const { data: version } = useQuery(queries.appVersion);
  const { data: update } = useQuery(queries.update);
  const setDialogOpen = useUpdater((s) => s.setDialogOpen);
  const blocked = useUpdateBlockReason();
  // aria-disabled (e não disabled): o botão continua recebendo o ponteiro para mostrar o motivo no tooltip.
  const button = (
    <Button
      size="sm"
      aria-disabled={blocked ? true : undefined}
      className="aria-disabled:cursor-not-allowed aria-disabled:bg-muted aria-disabled:text-muted-foreground"
      onClick={() => {
        if (!blocked) setDialogOpen(true);
      }}
    >
      {t("common:actions.update")}
    </Button>
  );
  return (
    <SettingsRow
      className="min-h-12 py-2.5"
      title={t("about.version")}
      description={update ? t("about.updateAvailable", { version: update.version }) : undefined}
      meta={version ?? FALLBACK_VERSION}
      control={
        !update ? undefined : blocked ? (
          <Tooltip>
            <TooltipTrigger asChild>{button}</TooltipTrigger>
            <TooltipContent>{t(`layout:update.${blocked}`)}</TooltipContent>
          </Tooltip>
        ) : (
          button
        )
      }
    />
  );
}

export default function SettingsPage() {
  const { t } = useTranslation("settings");
  return (
    <PageShell title={t("title")}>
      <Section title={t("general.title")}>
        <LanguageRow />
        <ThemeRow />
      </Section>

      <Section title={t("safety.title")}>
        {SAFETY_KEYS.map((key) => (
          <SettingSwitchRow key={key} settingKey={key} />
        ))}
      </Section>

      <Section title={t("about.title")}>
        <VersionRow />
        <SettingsRow title={t("about.anticheatTitle")} description={t("about.anticheatDescription")} />
      </Section>
    </PageShell>
  );
}
