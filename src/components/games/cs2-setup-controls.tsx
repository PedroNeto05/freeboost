import { type ReactNode, useId } from "react";
import { useTranslation } from "react-i18next";
import { CrosshairIcon } from "@/components/games/crosshair-icon";
import { type Section, SECTIONS } from "@/components/games/cs2-setup-sections";
import { SliderField } from "@/components/games/slider-field";
import { Cs2ViewmodelPresets } from "@/components/games/cs2-viewmodel-presets";
import { CollapsibleHeader } from "@/components/layout/collapsible-header";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent } from "@/components/ui/collapsible";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { CLASSIC_GAP_MIN, type Group, GROUPS, type Key, NOT_IN_PREVIEW, SETTINGS } from "@/previa/config";
import { VIEWMODEL_KEYS } from "@/previa/viewmodel-presets";
import { cn } from "@/lib/utils";
import { useCs2Setup } from "@/stores/cs2-setup";

/** Controles que o menu do jogo mostra em cada estilo de mira. */
const BARS = [0, 2, 4, 5, 7];
const STYLE_ONLY: Partial<Record<Key, number[]>> = {
  cl_crosshairdot: [0, 1, 2, 3, 4, 5, 7, 8, 9],
  cl_crosshair_length: BARS,
  cl_crosshair_gap: [0, 2, 3, 4, 5, 7, 8, 9],
  cl_crosshair_t: BARS,
};

type StyleValue = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9;
type HudColorValue = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12;
type ThreeValues = 0 | 1 | 2;

/** Texto de cada valor de uma opção de lista. */
function useChoiceLabel() {
  const { t } = useTranslation("games");
  return (key: Key, value: number) => {
    if (key === "cl_crosshairstyle") return t(`setup.style.${value as StyleValue}`);
    if (key === "cl_crosshair_drawoutline") return t(`setup.outline.${value as ThreeValues}`);
    if (key === "cl_hud_color") return t(`setup.hudColor.${value as HudColorValue}`);
    if (key === "cl_teammate_colors_show") return t(`setup.teammateColors.${value as ThreeValues}`);
    return t(`setup.telemetry.${value as ThreeValues}`);
  };
}

interface Numeric {
  default: number | boolean;
  min?: number;
  max?: number;
  step?: number;
  command?: readonly [number, number];
  options?: readonly number[];
  integer?: boolean;
}

/** Um controle, do tipo que a opção pede: interruptor, lista ou controle deslizante com campo. */
function Control({ name, describedBy }: { name: Key; describedBy?: string }) {
  const { t } = useTranslation("games");
  const choiceLabel = useChoiceLabel();
  const id = useId();
  const value = useCs2Setup((s) => s.values[name]);
  const initial = useCs2Setup((s) => s.file?.read.find((entry) => entry.name === name)?.value);
  const style = useCs2Setup((s) => s.values.cl_crosshairstyle);
  const setValue = useCs2Setup((s) => s.setValue);

  if (!(STYLE_ONLY[name]?.includes(style) ?? true)) return null;
  const label = t(`setup.option.${name}`);
  const setting: Numeric = SETTINGS[name];

  if (typeof setting.default === "boolean") {
    return (
      <div className="flex min-h-9 items-center justify-between gap-3">
        <div className="min-w-0 flex-1">
          {/* O rótulo inteiro também liga e desliga. */}
          <Label htmlFor={id} className="py-1.5 text-base leading-snug">
            {label}
          </Label>
        </div>
        <Switch
          id={id}
          aria-describedby={describedBy}
          checked={Boolean(value)}
          onCheckedChange={(checked) => setValue(name, checked)}
        />
      </div>
    );
  }

  if (setting.options) {
    // O Select só avisa da troca de valor. Escolher de novo a opção exibida também vale para a CFG.
    const confirmCurrent = (option: number) => {
      if (option === value) setValue(name, option);
    };
    // Cada estilo de mira vem com a miniatura, que o Radix repete no campo fechado.
    const icons = name === "cl_crosshairstyle";
    return (
      <div className={cn("flex flex-col gap-1.5", icons && "@container")}>
        <Label htmlFor={id} className="text-base">
          {label}
        </Label>
        <Select value={String(value)} onValueChange={(next) => setValue(name, Number(next))}>
          <SelectTrigger id={id} aria-describedby={describedBy} className="w-full text-base">
            <SelectValue />
          </SelectTrigger>
          {/* Abre abaixo do campo: alinhada ao item escolhido, a lista dos estilos não cabe na janela. */}
          <SelectContent position="popper">
            {setting.options.map((option) => (
              <SelectItem
                key={option}
                value={String(option)}
                textValue={choiceLabel(name, option)}
                onClick={() => confirmCurrent(option)}
                onPointerUp={(event) => {
                  if (event.pointerType === "mouse" && event.button === 0) confirmCurrent(option);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter" || event.key === " ") confirmCurrent(option);
                }}
              >
                {icons ? (
                  <>
                    <CrosshairIcon style={option} />
                    {/* No campo, o nome quebra em vez de ser cortado; numa coluna estreita, com letra menor. */}
                    <span className="min-w-0 text-left leading-tight whitespace-normal @max-[17rem]:text-sm @max-[17rem]:leading-tight">
                      {choiceLabel(name, option)}
                    </span>
                  </>
                ) : (
                  choiceLabel(name, option)
                )}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-1">
      <SliderField
        testId={`value-${name}`}
        label={label}
        value={Number(value)}
        initial={typeof initial === "number" ? initial : undefined}
        min={name === "cl_crosshair_gap" && style === 2 ? CLASSIC_GAP_MIN : setting.min!}
        max={setting.max!}
        step={setting.step ?? 1}
        accepts={setting.command ?? [setting.min!, setting.max!]}
        integer={setting.integer}
        describedBy={describedBy}
        onChange={(next, commit) => setValue(name, next, commit)}
      />
    </div>
  );
}

const CARD = "flex min-w-0 flex-col gap-4 rounded-lg border bg-card p-4";
/** Laterais do painel: iguais nas abas e nos blocos, com o lugar da barra de rolagem reservado nos dois. */
const PANEL_COLUMN = "px-1 [scrollbar-gutter:stable]";

/** Blocos lado a lado enquanto couberem; numa coluna estreita, um embaixo do outro. */
const GRID = "grid grid-cols-[repeat(auto-fit,minmax(min(100%,16rem),1fr))] items-start gap-3";

/** Cores prontas: só preenchem vermelho, verde e azul. */
const COLORS = [
  ["green", 0, 255, 0],
  ["yellow", 255, 255, 0],
  ["cyan", 0, 255, 255],
  ["white", 255, 255, 255],
  ["red", 255, 0, 0],
  ["pink", 255, 0, 255],
] as const;

/** Amostra da cor da mira e os atalhos de cor. A cor aqui é o dado da pessoa, não uma cor do tema. */
function ColorPicker() {
  const { t } = useTranslation("games");
  const r = useCs2Setup((s) => s.values.cl_crosshaircolor_r);
  const g = useCs2Setup((s) => s.values.cl_crosshaircolor_g);
  const b = useCs2Setup((s) => s.values.cl_crosshaircolor_b);
  const a = useCs2Setup((s) => s.values.cl_crosshaircolor_a);
  const setValue = useCs2Setup((s) => s.setValue);
  return (
    <div className="flex items-start gap-2">
      <div
        aria-hidden="true"
        data-testid="swatch"
        className="size-8 shrink-0 rounded-md border"
        style={{ backgroundColor: `rgba(${r}, ${g}, ${b}, ${a / 255})` }}
      />
      <div className="flex flex-wrap gap-2">
        {COLORS.map(([color, red, green, blue]) => (
          <Button
            key={color}
            type="button"
            variant="outline"
            size="icon"
            aria-label={t(`setup.color.${color}`)}
            title={t(`setup.color.${color}`)}
            aria-pressed={r === red && g === green && b === blue}
            className="aria-pressed:border-primary aria-pressed:ring-2 aria-pressed:ring-primary/50"
            onClick={() => {
              setValue("cl_crosshaircolor_r", red);
              setValue("cl_crosshaircolor_g", green);
              setValue("cl_crosshaircolor_b", blue);
            }}
          >
            <span className="size-4 rounded-full" style={{ backgroundColor: `rgb(${red}, ${green}, ${blue})` }} />
          </Button>
        ))}
      </div>
    </div>
  );
}

function SectionCard({ section }: { section: Section }) {
  const { t } = useTranslation("games");
  const id = useId();
  const stillWeapon = useCs2Setup((s) => s.stillWeapon);
  const outside = section.keys.filter(
    (key) => NOT_IN_PREVIEW.has(key) || (stillWeapon && VIEWMODEL_KEYS.some((weaponKey) => weaponKey === key)),
  );
  const noteId = `${id}-preview`;
  return (
    <section aria-labelledby={id} className={CARD}>
      <div>
        <h3 id={id} className="text-base font-semibold">
          {t(`setup.section.${section.id}`)}
        </h3>
        {outside.length > 0 ? (
          <p className="text-sm text-muted-foreground">
            <span id={noteId}>{t("setup.notInPreview")}</span>
            {outside.length < section.keys.length ? (
              <span>
                {" · "}
                {outside.map((key) => t(`setup.option.${key}`)).join(" · ")}
              </span>
            ) : null}
          </p>
        ) : null}
      </div>
      {section.id === "color" && <ColorPicker />}
      {section.keys.map((key) => (
        <Control key={key} name={key} describedBy={outside.includes(key) ? noteId : undefined} />
      ))}
    </section>
  );
}

/** Itens só da prévia: não vão para a CFG. */
function PreviewOnly({ children }: { children: ReactNode }) {
  const { t } = useTranslation("games");
  const id = useId();
  return (
    <section aria-labelledby={id} className={CARD}>
      <h3 id={id} className="text-base font-semibold">
        {t("setup.preview.only")}
      </h3>
      {children}
    </section>
  );
}

function PreviewSwitch({ name }: { name: "scoreboard" | "poor" }) {
  const { t } = useTranslation("games");
  const id = useId();
  const checked = useCs2Setup((s) => s[name]);
  const setView = useCs2Setup((s) => s.setView);
  return (
    <div className="flex min-h-9 items-center justify-between gap-3">
      <Label htmlFor={id} className="flex-1 py-1.5 text-base">
        {t(`setup.preview.${name}`)}
      </Label>
      <Switch id={id} checked={checked} onCheckedChange={(next) => setView({ [name]: next })} />
    </div>
  );
}

function HudView() {
  return (
    <PreviewOnly>
      <PreviewSwitch name="poor" />
    </PreviewOnly>
  );
}

function RadarView() {
  const { t } = useTranslation("games");
  const yaw = useCs2Setup((s) => s.yaw);
  const setView = useCs2Setup((s) => s.setView);
  return (
    <PreviewOnly>
      <PreviewSwitch name="scoreboard" />
      <SliderField
        label={t("setup.preview.yaw")}
        value={yaw}
        min={-180}
        max={180}
        step={1}
        accepts={[-180, 180]}
        onChange={(next) => setView({ yaw: next })}
      />
    </PreviewOnly>
  );
}

export function Cs2SetupControls() {
  const { t } = useTranslation("games");
  const group = useCs2Setup((s) => s.group);
  const setView = useCs2Setup((s) => s.setView);
  const groups = Object.keys(GROUPS) as Group[];

  return (
    <Tabs value={group} onValueChange={(next) => setView({ group: next as Group })} className="min-h-45 min-w-0 gap-2">
      {/* As abas ficam na mesma coluna dos blocos, que perdem a largura da barra de rolagem. */}
      <div data-testid="setup-tabs" className={cn("-my-1 shrink-0 overflow-hidden py-1", PANEL_COLUMN)}>
        <TabsList className="w-full px-2" aria-label={t("setup.groups")}>
          {groups.map((name) => (
            <TabsTrigger key={name} value={name} className="flex-auto px-1 text-[15px]">
              {t(`setup.group.${name}`)}
            </TabsTrigger>
          ))}
        </TabsList>
      </div>
      {/* A contenção mantém os blocos fora do cálculo de altura mínima da página. */}
      <TabsContent
        key={group}
        value={group}
        className={cn(
          "min-h-0 space-y-3 overflow-y-auto overscroll-y-contain scroll-py-1 py-1 [contain:size] focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
          PANEL_COLUMN,
        )}
      >
        {group === "viewmodel" && <Cs2ViewmodelPresets />}
        <div className={GRID}>
          {SECTIONS[group].main.map((section) => (
            <SectionCard key={section.id} section={section} />
          ))}
          {group === "radar" && <RadarView />}
          {group === "hud" && <HudView />}
        </div>
        {SECTIONS[group].more.length > 0 && (
          <Collapsible className="flex flex-col gap-3">
            <CollapsibleHeader variant="outline">{t("setup.more")}</CollapsibleHeader>
            <CollapsibleContent className={GRID}>
              {SECTIONS[group].more.map((section) => (
                <SectionCard key={section.id} section={section} />
              ))}
            </CollapsibleContent>
          </Collapsible>
        )}
      </TabsContent>
    </Tabs>
  );
}
