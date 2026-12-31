// Miniatura de cada estilo de mira para a lista "Estilo". A geometria é a da prévia grande (`crosshairShapes`).
import { type Config, DEFAULTS } from "@/previa/config";
import { crosshairShapes } from "@/previa/overlay";
import { useCs2Setup } from "@/stores/cs2-setup";

/**
 * Medidas fixas de exemplo, em pixels do jogo: as da pessoa podem deixar tudo minúsculo ou igual. Cabem no quadro de
 * SIZE pixels, contorno incluído, até no estilo 7, o que chega mais longe.
 */
const SAMPLE: Config = {
  ...DEFAULTS,
  cl_crosshair_length: 5,
  cl_crosshair_thickness: 2,
  cl_crosshair_gap: 4,
  cl_crosshair_t: false,
  cl_crosshairdot: false,
};
/** Aros e quadrado abrem mais, e o ponto sozinho engrossa, para a forma se ler no tamanho do ícone. */
const RING = { cl_crosshair_gap: 7 };
const BY_STYLE: Record<number, Partial<Config>> = {
  1: RING,
  3: RING,
  6: { cl_crosshair_thickness: 4 },
  8: RING,
  9: RING,
};
const SIZE = 28;

/** Um arco como caminho de SVG; a volta inteira são duas metades, que um comando só não desenha. */
function arcPath([radius, from, to]: [number, number, number]) {
  const point = (angle: number) => `${radius * Math.cos(angle)} ${radius * Math.sin(angle)}`;
  const arc = (angle: number) => `A ${radius} ${radius} 0 0 1 ${point(angle)}`;
  const middle = (from + to) / 2;
  return `M ${point(from)} ${arc(middle)} ${arc(to)}`;
}

export function CrosshairIcon({ style }: { style: number }) {
  const r = useCs2Setup((s) => s.values.cl_crosshaircolor_r);
  const g = useCs2Setup((s) => s.values.cl_crosshaircolor_g);
  const b = useCs2Setup((s) => s.values.cl_crosshaircolor_b);
  const { rects, arcs, thickness } = crosshairShapes(
    { ...SAMPLE, ...BY_STYLE[style], cl_crosshairstyle: style },
    0,
    0,
    1,
  );
  // A cor é o dado da pessoa, não uma cor do tema.
  const color = `rgb(${r}, ${g}, ${b})`;

  return (
    <svg
      aria-hidden="true"
      focusable="false"
      data-crosshair={style}
      viewBox={`${-SIZE / 2} ${-SIZE / 2} ${SIZE} ${SIZE}`}
      // A classe size-* impede que o campo e a lista reduzam o desenho ao tamanho dos ícones deles.
      className="size-7 rounded-md bg-game-preview"
    >
      {/* Contorno preto de 1 px por baixo de tudo, depois a cor. */}
      <g fill="black" stroke="black">
        {rects.map(([x, y, width, height]) => (
          <rect key={`${x} ${y}`} x={x - 1} y={y - 1} width={width + 2} height={height + 2} stroke="none" />
        ))}
        {arcs.map((arc) => (
          <path key={arc[1]} d={arcPath(arc)} fill="none" strokeWidth={thickness + 2} />
        ))}
      </g>
      <g data-testid="crosshair-shape" fill={color} stroke={color}>
        {rects.map(([x, y, width, height]) => (
          <rect key={`${x} ${y}`} x={x} y={y} width={width} height={height} stroke="none" />
        ))}
        {arcs.map((arc) => (
          <path key={arc[1]} d={arcPath(arc)} fill="none" strokeWidth={thickness} />
        ))}
      </g>
    </svg>
  );
}
