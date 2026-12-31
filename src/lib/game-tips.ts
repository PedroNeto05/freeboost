// Dicas que o próprio jogador aplica DENTRO do jogo (tela do CS2).
// Estas dicas o FreeBoost só mostra; não escreve em jogos, na Steam nem em launchers (nada de
// autoexec.cfg, cs2_user_convars ou opções de inicialização). Únicas exceções aprovadas: os perfis
// de vídeo e o benchmark do CS2 (src-tauri/src/cs2bench), iniciados pelo usuário, que editam só as
// configurações de vídeo do próprio jogo (cs2_video.txt), o contraste dos jogadores e os limites de
// FPS (cs2_machine_convars.vcfg), sempre com backup para reverter.
//
// Regra para comandos de console: só entram comandos que existem no jogo e funcionam
// sem sv_cheats. Na dúvida, fica de fora.
//
// Os textos (nome, valor, motivo, caminho no menu) ficam em `games:tips.<jogo>` (src/locales/*/games.json);
// aqui só a estrutura. O `id` de cada item é a chave do texto, então os tipos vêm do JSON em inglês.

import type games from "@/locales/en/games.json";
import type { Impact } from "./types";

type Tips = (typeof games)["tips"];
/** Jogos com dicas (mesmos ids de `games.rs`). */
export type TipsGameId = keyof Tips;

type SettingBase = {
  /** Nome no jogo em inglês (mostrado ao lado do nome traduzido, para quem joga em inglês). */
  original: string;
  /**
   * Selo de ganho (mesmos rótulos do Hardware). Só preencha quando o motivo sustentar o selo:
   * `none` = não muda o FPS (visibilidade, conforto), mostra "Sem efeito no FPS".
   */
  impact?: Impact;
};

type TipWithWhyId<G extends TipsGameId = TipsGameId> = {
  [K in keyof Tips[G]["settings"]]: "why" extends keyof Tips[G]["settings"][K] ? K : never;
}[keyof Tips[G]["settings"]];

type TipWithoutWhyId<G extends TipsGameId = TipsGameId> = Exclude<keyof Tips[G]["settings"], TipWithWhyId<G>>;

type GameSettingWithWhy<G extends TipsGameId = TipsGameId> = SettingBase & {
  /** Chave em `games:tips.<jogo>.settings` (nome, valor e motivo). */
  id: TipWithWhyId<G>;
  hasWhy?: true;
};

type GameSettingWithoutWhy<G extends TipsGameId = TipsGameId> = SettingBase & {
  /** Chave em `games:tips.<jogo>.settings` (nome e valor, sem motivo). */
  id: TipWithoutWhyId<G>;
  hasWhy: false;
};

export type GameSetting<G extends TipsGameId = TipsGameId> = GameSettingWithWhy<G> | GameSettingWithoutWhy<G>;

export function hasTipWhy<G extends TipsGameId>(setting: GameSetting<G>): setting is GameSettingWithWhy<G> {
  return setting.hasWhy !== false;
}

export interface GameTips<G extends TipsGameId = TipsGameId> {
  settings: GameSetting<G>[];
  /** Comandos de console; o motivo fica em `games:tips.<jogo>.commands.<id>`. */
  commands?: { command: string; id: keyof Tips[G]["commands"] }[];
}

/** Tweaks de energia e prioridade (itens do "FPS Boost" que valem para qualquer jogo). */
export const BASE_TWEAK_IDS = ["ultimate-power", "game-priority", "win32-priority", "game-mode"] as const;

export const GAME_TIPS: { [G in TipsGameId]: GameTips<G> } = {
  cs2: {
    settings: [
      { id: "displayMode", original: "Display Mode" },
      { id: "playerContrast", original: "Boost Player Contrast", impact: "none" },
      { id: "vsync", original: "Wait for Vertical Sync" },
      { id: "reflex", original: "NVIDIA Reflex Low Latency" },
      { id: "antiAliasing", original: "Multisampling Anti-Aliasing Mode" },
      { id: "shadowQuality", original: "Global Shadow Quality" },
      { id: "dynamicShadows", original: "Dynamic Shadows" },
      { id: "textureDetail", original: "Model / Texture Detail" },
      { id: "textureFiltering", original: "Texture Filtering Mode" },
      { id: "shaderDetail", original: "Shader Detail" },
      { id: "particleDetail", original: "Particle Detail" },
      { id: "ambientOcclusion", original: "Ambient Occlusion" },
      { id: "hdr", original: "High Dynamic Range", hasWhy: false },
      { id: "fsr", original: "FidelityFX Super Resolution" },
    ],
    commands: [
      // O mesmo limite dos perfis de vídeo.
      { command: "fps_max 999", id: "maxFps" },
    ],
  },
};
