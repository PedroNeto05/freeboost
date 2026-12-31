import type { Config } from "@/previa/config";

export const VIEWMODEL_KEYS = [
  "viewmodel_fov",
  "viewmodel_offset_x",
  "viewmodel_offset_y",
  "viewmodel_offset_z",
] as const satisfies readonly (keyof Config)[];

// Source 2 convar defaults and the CS2 preset tables from Skinvault and Reskins.
export const VIEWMODEL_PRESETS = [
  { id: 1, name: "desktop", values: [60, 1, 1, -1] },
  { id: 2, name: "classic", values: [68, 2.5, 0, -1.5] },
] as const;
