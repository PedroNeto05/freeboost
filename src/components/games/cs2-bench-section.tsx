import { useId, useState, type ReactNode } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import { Cs2BenchResultCard } from "@/components/games/cs2-bench-result";
import { FullBenchButton, FullBenchPanel } from "@/components/games/cs2-full-bench";
import { Blockers } from "@/components/games/cs2-bench-blockers";
import { StartWarningDialog } from "@/components/games/cs2-bench-dialogs";
import { FpsRestoreNotice } from "@/components/games/cs2-bench-fps-restore";
import { PendingBench } from "@/components/games/cs2-bench-pending";
import { Running } from "@/components/games/cs2-bench-running";
import { ProfileCard } from "@/components/games/cs2-profile-card";
import { InfoPopover } from "@/components/layout/info-popover";
import { Section } from "@/components/layout/section";
import { ProtectionOffDialog } from "@/components/restore/protection-off-dialog";
import { SettingsRow } from "@/components/layout/settings-row";
import { StatusMessage } from "@/components/layout/status-message";
import { CollapsibleHeader } from "@/components/layout/collapsible-header";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Collapsible, CollapsibleContent } from "@/components/ui/collapsible";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { cs2ProfilePhoto } from "@/lib/cs2-profile-photos";
import {
  keepAppliedScreen,
  profileScreenEdit,
  profileScreenSelection,
  sameSize,
  windowsSelection,
} from "@/lib/cs2bench";
import { errorMessage, formatHz, formatNumber, formatUnixDateTime } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate, queries, mutationKeys } from "@/lib/queries";
import type {
  Cs2ConvarSetting,
  Cs2DisplayMode,
  Cs2Profile,
  Cs2RoundVideoRequest,
  Cs2Screen,
  Cs2ScreenDraft,
  Cs2ScreenPreset,
  Cs2Size,
  Cs2VideoOverride,
  Cs2VideoRequest,
  Cs2VideoSetting,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { useCs2FullBench } from "@/stores/cs2-full-bench";
import { useSettings } from "@/stores/settings";

type VideoDraft = Record<string, string | null>;

function draftKey(videoTarget: string | null, profileId: string) {
  return `${videoTarget ?? ""}:${profileId}`;
}

type BenchmarkChoice = {
  profile: Cs2Profile;
  videoTarget: string;
  videoOverrides: Cs2VideoOverride[];
};

const KEEP_CURRENT = "keep-current";
const MSAA = "setting.msaa_samples";
const CMAA2 = "setting.r_csgo_cmaa_enable";
const CMAA2_MODE = "cmaa2";
const FPS_MAX = "fps_max";
const PLAYER_CONTRAST = "r_player_visibility_mode";

function draftValue(setting: Cs2VideoSetting, draft: VideoDraft | undefined) {
  const override = draft?.[setting.key];
  return override === undefined ? setting.value : override;
}

function countVideoChanges(profile: Cs2Profile, draft: VideoDraft | undefined, nvidia: boolean): number {
  const changes = new Set<string>();
  const pairedAntiAliasing = profile.settings.some((setting) => setting.key === MSAA);
  for (const setting of profile.settings) {
    if (setting.nvidiaOnly && !nvidia) continue;
    if ((setting.key === FPS_MAX || setting.key === PLAYER_CONTRAST) && setting.currentValueLabel === null) continue;
    const value = draftValue(setting, draft);
    const choice = setting.options.find((option) => option.value === value);
    if (choice && choice.label !== setting.currentValueLabel) {
      changes.add(pairedAntiAliasing && setting.key === CMAA2 ? MSAA : setting.key);
    }
  }
  return changes.size;
}

interface SettingOption {
  value: string;
  label: string;
  disabled?: boolean;
}

/** Uma configuração do CS2: nome, valor atual e as opções, com "Manter valor atual" no fim. */
function SettingSelect({
  label,
  note,
  value,
  options,
  disabled,
  canKeep = true,
  onChange,
}: {
  label: string;
  note: string | null;
  /** null = manter o valor atual. */
  value: string | null;
  options: SettingOption[];
  disabled?: boolean;
  canKeep?: boolean;
  onChange: (value: string | null) => void;
}) {
  const { t } = useTranslation("cs2bench");
  const id = useId();
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 py-2.5">
      <div className="min-w-0 flex-1">
        <label htmlFor={id} className="text-sm font-medium">
          {label}
        </label>
        {note !== null ? <p className="text-sm leading-relaxed text-muted-foreground">{note}</p> : null}
      </div>
      <Select
        value={value ?? KEEP_CURRENT}
        disabled={disabled}
        onValueChange={(next) => onChange(next === KEEP_CURRENT ? null : next)}
      >
        <SelectTrigger id={id} className="w-44">
          <SelectValue>
            {value === null
              ? t("profile.keepCurrent")
              : (options.find((option) => option.value === value)?.label ?? value)}
          </SelectValue>
        </SelectTrigger>
        <SelectContent position="popper">
          {options.map((option) => (
            <SelectItem key={option.value} value={option.value} disabled={option.disabled}>
              {option.label}
            </SelectItem>
          ))}
          {canKeep ? <SelectItem value={KEEP_CURRENT}>{t("profile.keepCurrent")}</SelectItem> : null}
        </SelectContent>
      </Select>
    </div>
  );
}

/** Ordem do menu do jogo. */
const DISPLAY_MODES: Cs2DisplayMode[] = ["windowed", "fullscreen", "fullscreenWindowed"];
const ASPECTS = ["0", "1", "2"] as const;
type Aspect = (typeof ASPECTS)[number];

const sizeValue = ({ width, height }: Cs2Size) => `${width}x${height}`;

/** Tela do CS2: a do perfil, com as escolhas do usuário por cima. */
function ScreenSettings({
  screen,
  preset,
  draft,
  onChange,
}: {
  screen: Cs2Screen;
  preset: Cs2ScreenPreset;
  draft: Cs2ScreenDraft | undefined;
  onChange: (draft: Cs2ScreenDraft) => void;
}) {
  const { t } = useTranslation("cs2bench");
  const edit = profileScreenEdit(screen, preset, draft);
  const chosen = profileScreenSelection(screen, preset, draft);
  const mode = chosen.displayMode ?? screen.displayMode;
  const size = chosen.resolution ?? screen;
  const supported = screen.resolutions.find((r) => sameSize(r, size));
  const aspect = supported?.aspect ?? screen.aspect;
  const rates = supported?.rates ?? [];
  const noModes = screen.resolutions.length === 0;
  const byWindows = mode !== "fullscreen";
  const nextHeight = edit.resolution?.height ?? 0;
  const heightChanges = screen.height > 0 && nextHeight > 0 && nextHeight !== screen.height;
  const aspectLabel = (value: Aspect) => t(`screen.aspect.${value}`);
  const current = (value: string) => t("profile.currentValue", { value });
  const currentAspect = ASPECTS[screen.aspect];
  const change = (next: Cs2ScreenDraft) => onChange({ ...draft, ...next });
  return (
    <section>
      <div className="flex items-center gap-1 pt-3">
        <h4 className="text-sm font-medium text-muted-foreground">{t("screen.title")}</h4>
        <InfoPopover label={t("screen.info")}>{t("screen.hint")}</InfoPopover>
      </div>
      <div className="divide-y">
        <SettingSelect
          label={t("screen.displayMode")}
          note={current(t(`screen.mode.${screen.displayMode}`))}
          value={chosen.displayMode ?? null}
          options={DISPLAY_MODES.map((value) => ({
            value,
            label: t(`screen.mode.${value}`),
            // Tela cheia numa resolução que o monitor não informa: o backend recusaria.
            disabled: value === "fullscreen" && value !== screen.displayMode && rates.length === 0,
          }))}
          onChange={(value) => change({ displayMode: value as Cs2DisplayMode | null })}
        />
        <SettingSelect
          label={t("screen.aspectRatio")}
          note={currentAspect ? current(aspectLabel(currentAspect)) : null}
          value={chosen.resolution ? String(aspect) : null}
          disabled={noModes}
          options={ASPECTS.filter((value) => screen.resolutions.some((r) => String(r.aspect) === value)).map(
            (value) => ({ value, label: aspectLabel(value) }),
          )}
          // A proporção só filtra a lista: escolher outra leva para a maior resolução dela.
          onChange={(value) => {
            if (value !== null && value === String(aspect)) return;
            const first = screen.resolutions.find((r) => String(r.aspect) === value);
            change({ resolution: first ? { width: first.width, height: first.height } : null });
          }}
        />
        <div>
          <SettingSelect
            label={t("screen.resolution")}
            note={current(sizeValue(screen))}
            value={chosen.resolution ? sizeValue(chosen.resolution) : null}
            disabled={noModes}
            options={screen.resolutions
              .filter((r) => r.aspect === aspect)
              .map((r) => ({ value: sizeValue(r), label: sizeValue(r) }))}
            onChange={(value) => {
              const next = screen.resolutions.find((r) => sizeValue(r) === value);
              change({ resolution: next ? { width: next.width, height: next.height } : null });
            }}
          />
          {heightChanges ? (
            <StatusMessage tone="warning" className="pb-2.5">
              {t("screen.crosshairWarning")}
            </StatusMessage>
          ) : null}
        </div>
        <SettingSelect
          label={t("screen.refreshRate")}
          note={
            byWindows
              ? t("screen.refreshByWindows")
              : current(screen.refreshRate ? formatHz(screen.refreshRate.hz) : t("screen.systemRate"))
          }
          value={edit.refreshRate ?? null}
          disabled={byWindows || rates.length === 0}
          options={rates.map((rate) => ({ value: rate.value, label: formatHz(rate.hz) }))}
          // Sem a taxa atual na resolução nova, não há o que manter.
          canKeep={
            !edit.refreshRate || !profileScreenEdit(screen, preset, { ...draft, refreshRate: undefined }).refreshRate
          }
          onChange={(value) => change({ refreshRate: value ?? undefined })}
        />
      </div>
      {noModes ? (
        <p className="border-t py-3 text-sm leading-relaxed text-muted-foreground">{t("screen.noModes")}</p>
      ) : null}
    </section>
  );
}

/** Escolhas que mudam alguma coisa: o valor atual e "manter" ficam de fora. */
function convarOverrides(settings: Cs2ConvarSetting[], draft: VideoDraft | undefined): Cs2VideoOverride[] {
  return settings.flatMap(({ key, options, currentValueLabel }) => {
    const chosen = options.find((option) => option.value === draft?.[key]);
    return chosen && chosen.label !== currentValueLabel ? [{ key, value: chosen.value }] : [];
  });
}

/** Limites de FPS: o do jogo é do perfil (999); o dos menus só muda quando o usuário escolhe. */
function ConvarSettings({
  inGame,
  settings,
  draft,
  onChange,
}: {
  inGame: ReactNode;
  settings: Cs2ConvarSetting[];
  draft: VideoDraft | undefined;
  onChange: (draft: VideoDraft) => void;
}) {
  const { t } = useTranslation("cs2bench");
  const edits = convarOverrides(settings, draft);
  return (
    <section>
      <h4 className="border-t pt-3 text-sm font-medium text-muted-foreground">{t("convars.title")}</h4>
      <div className="divide-y">
        {inGame}
        {settings.map((setting) => (
          <SettingSelect
            key={setting.key}
            label={setting.label}
            note={
              setting.currentValueLabel === null
                ? t("convars.unavailable")
                : t("profile.currentValue", { value: setting.currentValueLabel })
            }
            value={edits.find((edit) => edit.key === setting.key)?.value ?? null}
            options={setting.options}
            disabled={setting.options.length === 0}
            onChange={(value) => onChange({ ...draft, [setting.key]: value })}
          />
        ))}
      </div>
      <p className="border-t py-3 text-sm leading-relaxed text-muted-foreground">{t("convars.hint")}</p>
    </section>
  );
}

function ProfileSettings({
  profile,
  nvidia,
  screen,
  draft,
  screenDraft,
  convars,
  convarDraft,
  onChange,
  onScreenChange,
  onConvarChange,
  onReset,
}: {
  profile: Cs2Profile;
  nvidia: boolean;
  screen: Cs2Screen | null;
  draft: VideoDraft | undefined;
  screenDraft: Cs2ScreenDraft | undefined;
  convars: Cs2ConvarSetting[];
  convarDraft: VideoDraft | undefined;
  onChange: (key: string, value: string | null) => void;
  onScreenChange: (draft: Cs2ScreenDraft) => void;
  onConvarChange: (draft: VideoDraft) => void;
  onReset: () => void;
}) {
  const { t } = useTranslation("cs2bench");
  // MSAA e CMAA2 têm chaves separadas no arquivo, mas são opções do mesmo item no menu do jogo.
  const cmaa2 = profile.settings.some((setting) => setting.key === MSAA)
    ? profile.settings.find((setting) => setting.key === CMAA2)
    : undefined;
  // O limite no jogo é do perfil, mas fica junto do limite dos menus.
  const fpsMax = profile.settings.find((setting) => setting.key === FPS_MAX);
  const visibleSettings = profile.settings.filter(
    (setting) => setting.key !== FPS_MAX && !(cmaa2 && setting.key === CMAA2),
  );
  const edited =
    Object.keys(draft ?? {}).length > 0 ||
    convarOverrides(convars, convarDraft).length > 0 ||
    (screen !== null &&
      JSON.stringify(profileScreenEdit(screen, profile.screen, screenDraft)) !==
        JSON.stringify(profileScreenEdit(screen, profile.screen)));
  return (
    <Collapsible className="group/settings border-t">
      <h3>
        <CollapsibleHeader className="rounded-none">{t("profile.settings")}</CollapsibleHeader>
      </h3>
      <CollapsibleContent>
        <div className="border-t bg-muted/20">
          <div className="flex justify-end px-4 py-3">
            <Button variant="outline" disabled={!edited} onClick={onReset}>
              {t("profile.reset")}
            </Button>
          </div>
          <div
            role="region"
            aria-label={t("profile.settings")}
            className="max-h-[min(20rem,40dvh)] overflow-y-auto border-t px-4"
          >
            {profile.id === "skins" ? (
              <p className="pt-3 text-sm leading-relaxed text-muted-foreground">{t("profile.skinsDetails")}</p>
            ) : null}
            {screen ? (
              <ScreenSettings screen={screen} preset={profile.screen} draft={screenDraft} onChange={onScreenChange} />
            ) : null}
            <h4 className={cn("pt-3 text-sm font-medium text-muted-foreground", screen && "border-t")}>
              {t("profile.graphics")}
            </h4>
            <div className="divide-y">
              {visibleSettings.map((setting) => {
                const unsupported = setting.nvidiaOnly && !nvidia;
                // O jogo ainda não gravou a opção nesta conta: o perfil é aplicado sem ela.
                const unavailable = setting.options.length === 0;
                const pairedCmaa2 = setting.key === MSAA ? cmaa2 : undefined;
                const value =
                  pairedCmaa2 && draftValue(pairedCmaa2, draft) === "1" ? CMAA2_MODE : draftValue(setting, draft);
                const options = pairedCmaa2
                  ? [
                      ...setting.options.filter((option) => option.value === "0"),
                      { value: CMAA2_MODE, label: pairedCmaa2.label },
                      ...setting.options.filter((option) => option.value !== "0"),
                    ]
                  : setting.options;
                const msaaOff = setting.options.find((option) => option.value === "0")?.label;
                const cmaa2Current = pairedCmaa2?.options.some(
                  (option) => option.value === "1" && option.label === pairedCmaa2.currentValueLabel,
                );
                // Um arquivo editado à mão pode ter os dois ligados: mostra os dois.
                const msaaOn = setting.currentValueLabel !== null && setting.currentValueLabel !== msaaOff;
                const current =
                  !pairedCmaa2 || !cmaa2Current
                    ? setting.currentValueLabel
                    : msaaOn
                      ? `${setting.currentValueLabel} + ${pairedCmaa2.label}`
                      : pairedCmaa2.label;
                return (
                  <SettingSelect
                    key={setting.key}
                    label={pairedCmaa2 ? t("profile.antiAliasing") : setting.label}
                    note={
                      unsupported
                        ? t("profile.nvidiaOnly")
                        : unavailable
                          ? t("convars.unavailable")
                          : current !== null
                            ? t("profile.currentValue", { value: current })
                            : null
                    }
                    value={unsupported || unavailable ? null : value}
                    options={options}
                    disabled={unsupported || unavailable}
                    onChange={(next) => onChange(setting.key, next)}
                  />
                );
              })}
            </div>
            {fpsMax || convars.length > 0 ? (
              <ConvarSettings
                inGame={
                  fpsMax ? (
                    <SettingSelect
                      label={fpsMax.label}
                      note={
                        fpsMax.options.length === 0
                          ? t("convars.unavailable")
                          : fpsMax.currentValueLabel !== null
                            ? t("profile.currentValue", { value: fpsMax.currentValueLabel })
                            : null
                      }
                      value={fpsMax.options.length === 0 ? null : draftValue(fpsMax, draft)}
                      options={fpsMax.options}
                      disabled={fpsMax.options.length === 0}
                      onChange={(next) => onChange(fpsMax.key, next)}
                    />
                  ) : null
                }
                settings={convars}
                draft={convarDraft}
                onChange={onConvarChange}
              />
            ) : null}
          </div>
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}

/** Perfis de vídeo do CS2 (tela do CS2, aba Vídeo; só com o CS2 instalado). */
export function Cs2BenchSection() {
  const { t } = useTranslation(["cs2bench", "common"]);
  const { data: status } = useQuery(queries.cs2bench);
  const { data: results } = useQuery(queries.cs2benchResults);
  const { data: tweaks } = useQuery(queries.tweaks);
  const { data: windowsProfiles } = useQuery(queries.profiles);
  const phase = useCs2BenchStore((s) => s.phase);
  const fullRunning = useCs2FullBench((s) => s.running);
  const outcome = useCs2BenchStore((s) => s.outcome);
  const run = useCs2BenchStore((s) => s.run);
  const resume = useCs2BenchStore((s) => s.resume);

  const [profileId, setProfileId] = useState("competitive");
  const [drafts, setDrafts] = useState<Record<string, VideoDraft>>({});
  const [screenDrafts, setScreenDrafts] = useState<Record<string, Cs2ScreenDraft>>({});
  const [convarDrafts, setConvarDrafts] = useState<Record<string, VideoDraft>>({});
  const testNoteId = useId();
  const [selected, setSelected] = useState<BenchmarkChoice | null>(null);
  const [resumeOpen, setResumeOpen] = useState(false);
  const [restorePoint, setRestorePoint] = useState(() => useSettings.getState().autoRestorePoint);
  const [checkingRestorePoint, setCheckingRestorePoint] = useState(false);
  /** Proteção do Sistema desligada com "criar ponto" marcado: pergunta antes das rodadas. */
  const [protectionOff, setProtectionOff] = useState<{ message: string; choice: BenchmarkChoice } | null>(null);

  const applyVideo = useMutation({
    mutationKey: mutationKeys.cs2Files,
    mutationFn: ({ request }: { request: Cs2VideoRequest | Cs2RoundVideoRequest; screenDraft?: Cs2ScreenDraft }) =>
      api.cs2benchApplyVideo(request),
    onSuccess: (r, { request, screenDraft }) => {
      if (!r.ok) return toast.error(r.message);
      toast.success(r.message);
      if ("round" in request) return;
      const key = draftKey(request.videoTarget, request.profileId);
      // Já gravada: se o usuário mudar a resolução no jogo, o próximo Aplicar não pode trazer esta de volta.
      setScreenDrafts((previous) => ({
        ...previous,
        [key]: keepAppliedScreen(previous[key], screenDraft ?? {}),
      }));
      const sentConvars = request.convarOverrides;
      if (sentConvars?.length) {
        setConvarDrafts((previous) => {
          const draft = { ...previous[key] };
          for (const { key: convar, value } of sentConvars) {
            if (draft[convar] === value) delete draft[convar];
          }
          return { ...previous, [key]: draft };
        });
      }
    },
    onError: (error) => toast.error(i18n.t("cs2bench:toast.applyFailed"), { description: errorMessage(error) }),
    onSettled: () => invalidate("cs2bench", "gameBackups"),
  });

  const revert = useMutation({
    mutationKey: mutationKeys.cs2Files,
    mutationFn: api.cs2benchRevertVideo,
    onSuccess: (r) => (r.ok ? toast.success(r.message) : toast.error(r.message)),
    onError: (error) => toast.error(i18n.t("cs2bench:toast.revertFailed"), { description: errorMessage(error) }),
    // O backup original deixa de ser o "usado pelo Reverter" no card de backups da Restauração.
    onSettled: () => invalidate("cs2bench", "gameBackups"),
  });

  if (!status?.installed) return null;

  const running = phase === "running" || status.running;
  const pending = phase === "idle" ? status.pending : null;
  const profile = status.profiles.find((p) => p.id === profileId) ?? status.profiles[0];
  const profileDraftKey = draftKey(status.videoTarget, profile?.id ?? profileId);
  const blockers = [
    ...status.blockers,
    ...status.videoBlockers.filter((b) => !status.blockers.some((benchmarkBlocker) => benchmarkBlocker.id === b.id)),
  ];
  const busy =
    running ||
    fullRunning ||
    status.fullRestorePending ||
    phase === "awaitingRestart" ||
    status.pending !== null ||
    applyVideo.isPending ||
    revert.isPending ||
    checkingRestorePoint;
  const finished = outcome?.result;
  const latest = finished ? (results?.find((result) => result.id === finished.id) ?? finished) : (results?.[0] ?? null);
  const runs = status.rounds * 2;
  const hasPhotos = status.profiles.some((p) => cs2ProfilePhoto(p.id) !== undefined);

  const windowsFor = (p: Cs2Profile) => windowsProfiles?.find((w) => w.id === p.windowsProfileId);
  const selection = selected ? windowsSelection(windowsFor(selected.profile), tweaks) : null;

  const videoOverrides = (p: Cs2Profile): Cs2VideoOverride[] =>
    p.settings.flatMap((setting) => {
      const value = drafts[draftKey(status.videoTarget, p.id)]?.[setting.key];
      const unavailable = setting.options.length === 0 || (setting.nvidiaOnly && status.gpuVendor !== "nvidia");
      return value === undefined || unavailable ? [] : [{ key: setting.key, value }];
    });

  const screenEdit =
    status.screen && profile ? profileScreenEdit(status.screen, profile.screen, screenDrafts[profileDraftKey]) : {};
  const screenEdited = Object.keys(screenEdit).length > 0;
  const convarEdits = profile ? convarOverrides(status.convars, convarDrafts[profileDraftKey]) : [];
  const changeCount =
    profile && status.videoTarget
      ? countVideoChanges(profile, drafts[profileDraftKey], status.gpuVendor === "nvidia") +
        Object.keys(screenEdit).length +
        convarEdits.length
      : null;
  // O limite dos menus não é do perfil: só muda pelo Aplicar.
  const applyFirst = convarEdits.length > 0;
  // O antes e o depois precisam da mesma tela: o teste mantém a atual, e o Aplicar põe a do perfil.
  const testNote = applyFirst ? t("profile.applyFirst") : screenEdited ? t("profile.testKeepsScreen") : null;

  const changeVideo = (p: Cs2Profile, changedKey: string, value: string | null) => {
    setDrafts((previous) => {
      const draft = { ...previous[profileDraftKey] };
      const edit = (settingKey: string, settingValue: string | null) => {
        const setting = p.settings.find((s) => s.key === settingKey);
        if (!setting) return;
        if (setting.value === settingValue) delete draft[settingKey];
        else draft[settingKey] = settingValue;
      };
      if (changedKey === MSAA && p.settings.some((setting) => setting.key === CMAA2)) {
        edit(MSAA, value === CMAA2_MODE ? "0" : value);
        edit(CMAA2, value === null ? null : value === CMAA2_MODE ? "1" : "0");
      } else {
        edit(changedKey, value);
      }
      return { ...previous, [profileDraftKey]: draft };
    });
  };

  const launch = (choice: BenchmarkChoice, createRestorePoint: boolean) => {
    const sel = windowsSelection(windowsFor(choice.profile), tweaks);
    void run({
      profileId: choice.profile.id,
      changes: sel.changes,
      actions: sel.actions,
      createRestorePoint,
      videoTarget: choice.videoTarget,
      ...(choice.videoOverrides.length > 0 ? { videoOverrides: choice.videoOverrides } : {}),
    });
  };

  const start = async () => {
    const choice = selected;
    if (!choice || !selection) return;
    setSelected(null);
    // Proteção do Sistema desligada: perguntar AGORA, e não depois das rodadas "antes".
    if (restorePoint) {
      setCheckingRestorePoint(true);
      const off = await api.cs2benchRestorePointCheck().catch(() => null);
      setCheckingRestorePoint(false);
      if (off) {
        setProtectionOff({ message: off, choice });
        return;
      }
    }
    launch(choice, restorePoint);
  };

  return (
    <Section
      title={t("section.title")}
      titleAddon={
        <InfoPopover label={t("section.info")}>
          <p>{t("section.description", { count: status.rounds })}</p>
          <p>{t("profile.savedTo")}</p>
        </InfoPopover>
      }
    >
      {running ? <Running /> : null}

      {pending && !running ? <PendingBench pending={pending} onContinue={() => setResumeOpen(true)} /> : null}

      {!running ? <FpsRestoreNotice status={status} /> : null}

      {profile ? (
        <div className="@container flex min-h-0 flex-col">
          <div
            role="group"
            aria-label={t("profile.choose")}
            className={cn("grid grid-cols-2 gap-2 px-4 pt-3 @min-[57rem]:grid-cols-4", hasPhotos ? "pb-2" : "pb-3")}
          >
            {status.profiles.map((p) => (
              <ProfileCard key={p.id} profile={p} selected={profile.id === p.id} onSelect={() => setProfileId(p.id)} />
            ))}
          </div>
          {hasPhotos ? (
            <p className="px-4 pb-3 text-[13px] text-muted-foreground">{t("profile.photoCaption")}</p>
          ) : null}
          <ProfileSettings
            profile={profile}
            // Sem o arquivo de vídeo (Steam fechada), a placa é desconhecida: não diz que falta uma NVIDIA.
            nvidia={status.gpuVendor === "nvidia" || !status.steamLoggedIn || status.videoTarget === null}
            screen={status.screen}
            draft={drafts[profileDraftKey]}
            screenDraft={screenDrafts[profileDraftKey]}
            convars={status.convars}
            convarDraft={convarDrafts[profileDraftKey]}
            onChange={(key, value) => changeVideo(profile, key, value)}
            onScreenChange={(draft) => setScreenDrafts((previous) => ({ ...previous, [profileDraftKey]: draft }))}
            onConvarChange={(draft) => setConvarDrafts((previous) => ({ ...previous, [profileDraftKey]: draft }))}
            onReset={() => {
              setDrafts((previous) => ({ ...previous, [profileDraftKey]: {} }));
              setScreenDrafts((previous) => ({ ...previous, [profileDraftKey]: {} }));
              setConvarDrafts((previous) => ({ ...previous, [profileDraftKey]: {} }));
            }}
          />
          {changeCount !== null ? (
            <p role="status" className="border-t px-4 py-2.5 text-sm text-muted-foreground tabular-nums">
              {t("profile.changeCount", { count: changeCount, total: formatNumber(changeCount) })}
            </p>
          ) : null}
          <div className="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t bg-card px-4 py-3">
            {testNote !== null ? (
              <p id={testNoteId} className="min-w-0 flex-1 text-sm text-muted-foreground">
                {testNote}
              </p>
            ) : null}
            <Button
              variant="outline"
              aria-describedby={testNote !== null ? testNoteId : undefined}
              disabled={
                busy || applyFirst || status.blockers.length > 0 || !status.videoTarget || !tweaks || !windowsProfiles
              }
              onClick={() => {
                if (!status.videoTarget) return;
                setSelected({ profile, videoTarget: status.videoTarget, videoOverrides: videoOverrides(profile) });
              }}
            >
              {t("profile.start")}
            </Button>
            <FullBenchButton
              videoTarget={status.videoTarget}
              disabled={busy || status.blockers.length > 0}
              rounds={status.rounds}
              plan={status.fullPlan}
            />
            <Button
              disabled={busy || !status.videoTarget || status.videoBlockers.length > 0}
              onClick={() => {
                if (!status.videoTarget) return;
                applyVideo.mutate({
                  request: {
                    profileId: profile.id,
                    videoTarget: status.videoTarget,
                    videoOverrides: videoOverrides(profile),
                    ...(screenEdited ? { screen: screenEdit } : {}),
                    ...(convarEdits.length > 0 ? { convarOverrides: convarEdits } : {}),
                  },
                  screenDraft: screenDrafts[profileDraftKey] ?? {},
                });
              }}
            >
              {applyVideo.isPending ? <Spinner /> : null}
              {t("common:actions.apply")}
            </Button>
          </div>
        </div>
      ) : null}

      {!running && blockers.length > 0 && blockers[0]?.id !== "notInstalled" ? <Blockers blockers={blockers} /> : null}

      <FullBenchPanel
        rounds={status.rounds}
        restorePending={status.fullRestorePending}
        savedReport={status.fullReport}
        application={{
          status,
          disabled: busy || status.fpsRestorePending || status.videoBlockers.length > 0,
          apply: (request) => applyVideo.mutate({ request }),
        }}
      />
      {latest && !running ? <Cs2BenchResultCard result={latest} /> : null}

      {status.videoBackupAt !== null ? (
        <SettingsRow
          title={t("revert.title")}
          description={
            status.pending
              ? t("revert.pendingFirst")
              : t("revert.backupFrom", { date: formatUnixDateTime(status.videoBackupAt) })
          }
          control={
            <Button
              variant="outline"
              disabled={busy || !status.videoTarget}
              onClick={() => {
                if (status.videoTarget) revert.mutate(status.videoTarget);
              }}
            >
              {revert.isPending ? <Spinner /> : null}
              {t("revert.button")}
            </Button>
          }
        />
      ) : null}

      <StartWarningDialog
        open={selected !== null}
        onOpenChange={(o) => (o ? undefined : setSelected(null))}
        runs={runs}
        mayRestart={selection?.restart ?? false}
        confirmLabel={t("start.confirm")}
        onConfirm={() => void start()}
      >
        {selected && selection ? (
          <>
            <p>
              <Trans
                t={t}
                i18nKey={
                  selection.changes.length + selection.actions.length > 0 ? "start.summary" : "start.summaryNone"
                }
                count={selection.changes.length + selection.actions.length}
                values={{ profile: selected.profile.name, windowsProfile: windowsFor(selected.profile)?.name ?? "" }}
                components={{ name: <span className="font-medium text-foreground" /> }}
              />
            </p>
            <label className="flex cursor-pointer items-center gap-2.5 text-sm text-foreground">
              <Checkbox checked={restorePoint} onCheckedChange={(c) => setRestorePoint(c === true)} />
              {t("start.restorePoint")}
            </label>
          </>
        ) : null}
      </StartWarningDialog>

      <StartWarningDialog
        open={resumeOpen}
        onOpenChange={setResumeOpen}
        runs={status.rounds}
        mayRestart={false}
        confirmLabel={t("start.resumeConfirm")}
        onConfirm={() => {
          setResumeOpen(false);
          void resume();
        }}
      />

      <ProtectionOffDialog
        open={protectionOff !== null}
        onOpenChange={(o) => (o ? undefined : setProtectionOff(null))}
        message={protectionOff?.message ?? ""}
        continueLabel={t("start.withoutPoint")}
        onContinue={() => {
          if (protectionOff) launch(protectionOff.choice, false);
          setProtectionOff(null);
        }}
      />
    </Section>
  );
}
