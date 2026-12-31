import type { Config } from "./config";

/** Metade para longe de zero: `Math.round(-2.5)` daria -2. */
const roundAway = (value: number) => Math.sign(value) * Math.floor(Math.abs(value) + 0.5);

/**
 * Pixels da mira na altura escolhida. A Valve confirma que o jogo reescala (notas de 23/09/2026), mas não o
 * arredondamento: a regra vem de setposgg/cs2-crosshair, sem medição publicada, assim como o padrão de 1080. Um valor
 * definido nunca some: fica em pelo menos 1 px (ou -1, no espaçamento negativo).
 */
export function scaleCrosshair(config: Config, height: number, authoredHeight = 1080): Config {
  const pixels = (value: number) =>
    value ? Math.sign(value) * Math.max(1, Math.abs(roundAway((value * height) / authoredHeight))) : 0;
  return {
    ...config,
    cl_crosshair_length: pixels(config.cl_crosshair_length),
    cl_crosshair_thickness: Math.max(1, pixels(config.cl_crosshair_thickness)),
    cl_crosshair_gap: pixels(config.cl_crosshair_gap),
  };
}
