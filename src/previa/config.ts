// Lista única das opções do configurador de CS2: controles, prévia e motor de CFG saem daqui.
//
// `default`: padrão do jogo. `min`/`max`/`step`: limites do controle no menu do jogo. `command`: limites que o comando
// aceita, quando são diferentes (uma CFG importada pode trazer um valor fora do menu). Fontes: os arquivos públicos do
// SteamDatabase/GameTracking-CS2 (DumpSource2/convars.txt e as telas panorama/layout/settings). Só entram comandos
// marcados `archive` e sem `cheat` (nada que dependa de sv_cheats ou seja de desenvolvimento).
//
// `integer`: o CS2 só aceita número inteiro. Provado no console para espessura, tamanho e espaçamento da mira
// ("Error parsing string '20.4' as int": o valor antigo fica). Cores são inteiras pelo próprio comando; o FOV fica
// inteiro por falta de qualquer valor quebrado conhecido. O resto aceita casas decimais.
import type { CfgSetting } from "@/lib/cs2-cfg";
import { readCfg } from "@/lib/cs2-cfg";
import { VIEWMODEL_KEYS, VIEWMODEL_PRESETS } from "@/previa/viewmodel-presets";

interface Setting {
  default: number | boolean;
  min?: number;
  max?: number;
  step?: number;
  command?: readonly [number, number];
  /** valores aceitos, na ordem em que o menu mostra */
  options?: readonly number[];
  integer?: boolean;
  /** Nome antigo (CS:GO): não é lido nem convertido, a tela só avisa. */
  legacy?: string;
}

const TELEMETRY = { default: 1, options: [0, 1, 2] } as const;

export const SETTINGS = {
  // Mira
  cl_crosshairstyle: { default: 7, options: [4, 3, 8, 6, 9, 0, 1, 2, 5, 7] },
  cl_crosshaircolor_r: { default: 0, min: 0, max: 255, integer: true, legacy: "cl_crosshaircolor" },
  cl_crosshaircolor_g: { default: 255, min: 0, max: 255, integer: true, legacy: "cl_crosshaircolor" },
  cl_crosshaircolor_b: { default: 0, min: 0, max: 255, integer: true, legacy: "cl_crosshaircolor" },
  cl_crosshaircolor_a: { default: 255, min: 0, max: 255, integer: true },
  cl_crosshair_drawoutline: { default: 1, options: [1, 2, 0] },
  cl_crosshair_thickness: { default: 2, min: 0, max: 32, integer: true, legacy: "cl_crosshairthickness" },
  cl_crosshairdot: { default: false },
  cl_crosshair_length: { default: 8, min: 0, max: 255, integer: true, legacy: "cl_crosshairsize" },
  // No estilo 2 o menu vai de -10 a 128 (CLASSIC_GAP_MIN).
  cl_crosshair_gap: {
    default: 4,
    min: 0,
    max: 128,
    command: [-3840, 3840],
    integer: true,
    legacy: "cl_crosshairgap",
  },
  cl_crosshair_t: { default: false },
  cl_ironsight_usecrosshaircolor: { default: false },
  cl_ironsight_dot_scale: { default: 1, min: 0.1, max: 2, step: 0.01 },
  cl_crosshair_recoil: { default: true },
  // Viewmodel
  viewmodel_fov: { default: 60, min: 60, max: 68, integer: true },
  viewmodel_offset_x: { default: 1, min: -2, max: 2.5, step: 0.1 },
  viewmodel_offset_y: { default: 1, min: -2, max: 2, step: 0.1 },
  viewmodel_offset_z: { default: -1, min: -2, max: 2, step: 0.1 },
  cl_prefer_lefthanded: { default: false },
  // Radar
  cl_hud_radar_scale: { default: 1, min: 0.8, max: 1.3, step: 0.01 },
  cl_radar_scale: { default: 0.7, min: 0.25, max: 1, step: 0.01 },
  cl_radar_always_centered: { default: true },
  cl_radar_rotate: { default: true },
  cl_radar_square_with_scoreboard: { default: true },
  cl_hud_radar_background_alpha: { default: 0.627, min: 0, max: 1, step: 0.01 },
  cl_hud_radar_blur_background: { default: true },
  cl_hud_radar_map_additive: { default: true },
  cl_radar_square_always: { default: false },
  cl_radar_scale_dynamic: { default: false },
  cl_radar_scale_alternate: { default: 1, min: 0.25, max: 1, step: 0.01 },
  // HUD
  cl_showloadout: { default: true },
  hud_scaling: { default: 1, min: 0.9, max: 1.1, step: 0.01 },
  safezonex: { default: 1, min: 0, max: 1, step: 0.01 },
  safezoney: { default: 1, min: 0.8, max: 1, step: 0.01 },
  cl_hud_color: { default: 0, options: [0, 12, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] },
  cl_hud_telemetry_frametime_show: TELEMETRY,
  cl_hud_telemetry_ping_show: TELEMETRY,
  cl_teamcounter_playercount_instead_of_avatars: { default: false },
  cl_teammate_colors_show: { default: 1, options: [0, 1, 2] },
  cl_hud_telemetry_net_misdelivery_show: TELEMETRY,
  cl_weapon_selection_rarity_color: { default: false },
} satisfies Record<string, Setting>;

export const CLASSIC_GAP_MIN = -10;

export type Key = keyof typeof SETTINGS;
export type Config = { [K in Key]: (typeof SETTINGS)[K]["default"] extends boolean ? boolean : number };

export const DEFAULTS = Object.fromEntries(Object.entries(SETTINGS).map(([key, s]) => [key, s.default])) as Config;

const keys = Object.keys(SETTINGS) as Key[];
const between = (from: Key, to: Key) => keys.slice(keys.indexOf(from), keys.indexOf(to) + 1);

/** Ordem dos grupos como no jogo. Em cada um, o mais usado fica à vista e o resto em "Mais opções". */
export const GROUPS = {
  crosshair: { main: between("cl_crosshairstyle", "cl_crosshair_recoil"), more: [] as Key[] },
  viewmodel: { main: between("viewmodel_fov", "cl_prefer_lefthanded"), more: [] as Key[] },
  radar: {
    main: between("cl_hud_radar_scale", "cl_radar_square_with_scoreboard"),
    more: between("cl_hud_radar_background_alpha", "cl_radar_scale_alternate"),
  },
  hud: {
    main: between("cl_showloadout", "cl_hud_telemetry_ping_show"),
    more: between("cl_teamcounter_playercount_instead_of_avatars", "cl_weapon_selection_rarity_color"),
  },
};
export type Group = keyof typeof GROUPS;

/**
 * Vão para a CFG, mas a prévia não mostra: falta prova do efeito ou o momento do jogo em que ele aparece. A tela avisa
 * uma vez no bloco e associa o aviso aos controles correspondentes.
 */
export const NOT_IN_PREVIEW: ReadonlySet<Key> = new Set<Key>([
  "cl_ironsight_usecrosshaircolor",
  "cl_ironsight_dot_scale",
  "cl_crosshair_recoil",
  "cl_radar_scale_dynamic",
  "cl_radar_scale_alternate",
]);

/**
 * Todas as opções editáveis na tela, para o motor de CFG. Os limites são os que o comando aceita (não só os do menu),
 * para não recusar um valor importado ou digitado.
 */
export function cfgSettings(): CfgSetting[] {
  return keys.map((name): CfgSetting => {
    const s: Setting = SETTINGS[name];
    const legacy = s.legacy;
    if (typeof s.default === "boolean") return { name, type: "boolean", default: s.default, legacy };
    if (s.options)
      return { name, type: "choice", default: s.default, values: [...s.options].sort((a, b) => a - b), legacy };
    const [min, max] = s.command ?? [s.min!, s.max!];
    const integer = s.integer ?? false;
    const setting: CfgSetting = { name, type: "number", default: s.default, min, max, integer, legacy };
    const presetIndex = VIEWMODEL_KEYS.findIndex((key) => key === name);
    if (presetIndex >= 0) {
      setting.preset = {
        command: "viewmodel_presetpos",
        values: Object.fromEntries(VIEWMODEL_PRESETS.map(({ id, values }) => [id, values[presetIndex]])),
      };
    }
    return setting;
  });
}

/**
 * `cl_crosshair_screen_height` do arquivo importado, se houver. As fontes públicas o descrevem como a altura de tela em
 * que os tamanhos da mira foram criados; aqui ele só escala a mira da prévia. NÃO PROVADO no jogo. Não é uma opção
 * editável: a linha fica como está no arquivo e nunca é acrescentada na exportação.
 */
export function authoredScreenHeight(bytes: Uint8Array): number | undefined {
  const found = readCfg(bytes, [
    { name: "cl_crosshair_screen_height", type: "number", default: 1080, min: 240, max: 1_000_000 },
  ]).read[0];
  return found?.value as number | undefined;
}
