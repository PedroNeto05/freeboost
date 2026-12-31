// Só a disposição na tela: os blocos com título de cada grupo. A lista das opções continua em `previa/config.ts`.
import type { Group, Key } from "@/previa/config";

export type SectionId =
  | "shape"
  | "color"
  | "scope"
  | "position"
  | "view"
  | "radarSize"
  | "radarBehavior"
  | "radarBackground"
  | "radarShape"
  | "hudScreen"
  | "hudMargins"
  | "network"
  | "team"
  | "other";

export interface Section {
  id: SectionId;
  keys: Key[];
}

/** `main` fica à vista; `more`, em "Mais opções" (os mesmos itens de `GROUPS`). */
export const SECTIONS: Record<Group, { main: Section[]; more: Section[] }> = {
  crosshair: {
    main: [
      {
        id: "shape",
        keys: [
          "cl_crosshairstyle",
          "cl_crosshair_length",
          "cl_crosshair_thickness",
          "cl_crosshair_gap",
          "cl_crosshairdot",
          "cl_crosshair_t",
        ],
      },
      {
        id: "color",
        keys: [
          "cl_crosshaircolor_r",
          "cl_crosshaircolor_g",
          "cl_crosshaircolor_b",
          "cl_crosshaircolor_a",
          "cl_crosshair_drawoutline",
        ],
      },
      { id: "scope", keys: ["cl_ironsight_usecrosshaircolor", "cl_ironsight_dot_scale", "cl_crosshair_recoil"] },
    ],
    more: [],
  },
  viewmodel: {
    main: [
      { id: "position", keys: ["viewmodel_offset_x", "viewmodel_offset_y", "viewmodel_offset_z"] },
      { id: "view", keys: ["viewmodel_fov", "cl_prefer_lefthanded"] },
    ],
    more: [],
  },
  radar: {
    main: [
      { id: "radarSize", keys: ["cl_hud_radar_scale", "cl_radar_scale"] },
      {
        id: "radarBehavior",
        keys: ["cl_radar_always_centered", "cl_radar_rotate", "cl_radar_square_with_scoreboard"],
      },
    ],
    more: [
      {
        id: "radarBackground",
        keys: ["cl_hud_radar_background_alpha", "cl_hud_radar_blur_background", "cl_hud_radar_map_additive"],
      },
      { id: "radarShape", keys: ["cl_radar_square_always", "cl_radar_scale_dynamic", "cl_radar_scale_alternate"] },
    ],
  },
  hud: {
    main: [
      { id: "hudScreen", keys: ["cl_showloadout", "hud_scaling", "cl_hud_color"] },
      { id: "hudMargins", keys: ["safezonex", "safezoney"] },
      { id: "network", keys: ["cl_hud_telemetry_frametime_show", "cl_hud_telemetry_ping_show"] },
    ],
    more: [
      { id: "team", keys: ["cl_teamcounter_playercount_instead_of_avatars", "cl_teammate_colors_show"] },
      { id: "other", keys: ["cl_hud_telemetry_net_misdelivery_show", "cl_weapon_selection_rarity_color"] },
    ],
  },
};
