// Mira (Canvas 2D, em pixels do jogo) e, numa tela lógica de 1080 linhas, o HUD e o radar montados com recortes de
// capturas do jogo (src/previa/hud, ver docs/cs2-preview-art.md). As cores aqui são as do jogo, não as do tema do app.
import { type CSSProperties, Fragment, type ReactNode, type RefObject, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatNumber, formatTenths } from "@/lib/format";
import { useSettings } from "@/stores/settings";
import fundo from "./ak/fundo.webp?no-inline";
import type { Config } from "./config";
import data from "./hud/sprites.json";

type Rect = [x: number, y: number, width: number, height: number];
type Arc = [radius: number, from: number, to: number];

/**
 * Retângulos e arcos da mira, em pixels do canvas, centrados em (cx, cy). `k` converte pixel do jogo em pixel do canvas;
 * `minLine` é a menor largura de linha no canvas (a lupa usa, para uma mira enorme reduzida não sumir).
 *
 * Só a cruz estática foi conferida pixel a pixel no jogo. As outras formas seguem a geometria publicada para o CS2: o
 * tamanho só vale nas barras, o anel começa no espaçamento e o quadrado cerca um vão de duas vezes o espaçamento. O raio
 * dos arcos do estilo 7 depende da precisão da arma na mão; aqui eles ficam logo depois das barras.
 */
export function crosshairShapes(c: Config, cx: number, cy: number, k: number, minLine = 0) {
  const len = c.cl_crosshair_length * k;
  const th = Math.max(Math.max(1, c.cl_crosshair_thickness) * k, minLine);
  const gap = c.cl_crosshair_gap * k;
  const style = c.cl_crosshairstyle;
  const rects: Rect[] = [];
  const arcs: Arc[] = [];
  let thickness = th;

  const bars = () => {
    if (len <= 0) return;
    if (!c.cl_crosshair_t) rects.push([cx - th / 2, cy - gap - len, th, len]);
    rects.push([cx - th / 2, cy + gap, th, len]);
    rects.push([cx - gap - len, cy - th / 2, len, th]);
    rects.push([cx + gap, cy - th / 2, len, th]);
  };
  const quadrants = (radius: number) => {
    for (let i = 0; i < 4; i++) arcs.push([radius, i * (Math.PI / 2) + 0.3, (i + 1) * (Math.PI / 2) - 0.3]);
  };
  if (style === 1) arcs.push([Math.max(0, gap + th / 2), 0, Math.PI * 2]);
  else if (style === 3) {
    thickness = Math.max(th - k, k, minLine);
    arcs.push([Math.max(gap, k) + th - thickness / 2, 0, Math.PI * 2]);
  } else if (style === 9) quadrants(Math.max(gap, k) + th / 2);
  else if (style === 8) {
    const hole = Math.max(0, gap);
    const r = hole + th;
    rects.push([cx - r, cy - r, r * 2, th], [cx - r, cy + hole, r * 2, th]);
    rects.push([cx - r, cy - r, th, r * 2], [cx + hole, cy - r, th, r * 2]);
  } else if (style !== 6) {
    bars();
    if (style === 7) quadrants(Math.max(0, gap + len) + th * 1.5);
  }
  if (c.cl_crosshairdot || style === 6) rects.push([cx - th / 2, cy - th / 2, th, th]);
  return { rects, arcs, thickness };
}

/**
 * Ampliação em que a mira inteira, com o contorno, cabe num canvas de lado `side`, em pixels do canvas por pixel do
 * jogo. A folga e a maior ampliação acompanham o lado: uma lupa maior mostra uma mira maior.
 */
export function magnifierZoom(c: Config, side: number) {
  const { rects, arcs, thickness } = crosshairShapes(c, 0, 0, 1);
  const extent = Math.max(
    1,
    ...rects.flatMap(([x, y, w, h]) => [-x, -y, x + w, y + h]),
    ...arcs.map(([radius]) => radius + thickness / 2),
  );
  const zoom = Math.min(side / 12, (side / 2 - side / 48) / (extent + 1));
  // Par: quem desenha com um pixel de canvas por pixel da tela usa a metade do zoom de um canvas com o dobro do lado.
  return zoom >= 2 ? Math.floor(zoom / 2) * 2 : zoom;
}

function drawCrosshair(ctx: CanvasRenderingContext2D, c: Config, cx: number, cy: number) {
  const { rects, arcs, thickness } = crosshairShapes(c, cx, cy, 1);
  const alpha = c.cl_crosshaircolor_a / 255;
  const outline = c.cl_crosshair_drawoutline;
  const strokeArcs = (width: number, dx = 0, dy = 0, ends = 0) => {
    ctx.lineWidth = width;
    for (const [r, a, b] of arcs) {
      const extra = r > 0 ? ends / r : 0;
      ctx.beginPath();
      ctx.arc(cx + dx, cy + dy, r, a - extra, b + extra);
      ctx.stroke();
    }
  };
  if (outline) {
    ctx.fillStyle = ctx.strokeStyle = `rgba(0,0,0,${alpha})`;
    const after = outline === 1 ? 1 : 0; // meio contorno: só em cima e à esquerda
    for (const [x, y, w, h] of rects) ctx.fillRect(Math.round(x) - 1, Math.round(y) - 1, w + 1 + after, h + 1 + after);
    if (outline === 1) strokeArcs(thickness + 2, 0, 0, 1);
    else strokeArcs(thickness, -1, -1);
  }
  ctx.fillStyle =
    ctx.strokeStyle = `rgba(${c.cl_crosshaircolor_r},${c.cl_crosshaircolor_g},${c.cl_crosshaircolor_b},${alpha})`;
  for (const [x, y, w, h] of rects) ctx.fillRect(Math.round(x), Math.round(y), w, h);
  strokeArcs(thickness);
}
type CanvasSize = { width: number; height: number };

export function Crosshair({
  config,
  size: { width, height },
  ref,
}: {
  config: Config;
  size: CanvasSize;
  ref: RefObject<HTMLCanvasElement | null>;
}) {
  useEffect(() => {
    const ctx = ref.current?.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, width, height);
    drawCrosshair(ctx, config, Math.floor(width / 2), Math.floor(height / 2));
  }, [config, width, height, ref]);
  // O navegador amplia só esta camada, com a interpolação normal do canvas.
  return <canvas ref={ref} width={width} height={height} className="absolute inset-0 size-full" aria-hidden="true" />;
}

/** Passo das setas, em fração da área livre. */
const MAGNIFIER_STEP = 0.02;
const ARROWS: Record<string, [number, number]> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};
/** Limites da lupa: nunca menor que isto na tela (nem que o padrão, se ele for menor)... */
const MAGNIFIER_MIN_PX = 64;
/** ...nem maior que esta fração da altura da prévia. O padrão é a outra (até 96px, `h-[26%] max-h-24`). */
const MAGNIFIER_MAX_SIZE = 0.5;
const MAGNIFIER_DEFAULT_SIZE = 0.26;
/** Passo de + e -, em fração da altura da prévia. */
const MAGNIFIER_SIZE_STEP = 0.02;
/** Lado, em pixels de CSS, do interior da lupa padrão: vale até a primeira medida. */
const MAGNIFIER_CONTENT = 94;
const SIZE_KEYS: Record<string, number> = { "+": 1, "=": 1, "-": -1 };
/** Cantos que redimensionam: direção de cada um a partir do centro e a marca desenhada nele. */
const CORNERS = [
  {
    x: -1,
    y: -1,
    class: "top-0 left-0 cursor-nwse-resize before:top-1 before:left-1 before:border-t-2 before:border-l-2",
  },
  {
    x: 1,
    y: -1,
    class: "top-0 right-0 cursor-nesw-resize before:top-1 before:right-1 before:border-t-2 before:border-r-2",
  },
  {
    x: -1,
    y: 1,
    class: "bottom-0 left-0 cursor-nesw-resize before:bottom-1 before:left-1 before:border-b-2 before:border-l-2",
  },
  {
    x: 1,
    y: 1,
    class: "right-0 bottom-0 cursor-nwse-resize before:right-1 before:bottom-1 before:border-r-2 before:border-b-2",
  },
] as const;
const toFraction = (n: number) => Math.min(1, Math.max(0, n));
type Point = { x: number; y: number };

/** Onde a lupa fica com o canto em (left, top), em pixels da tela, como fração da área livre da prévia. */
function magnifierFraction(element: HTMLElement, left: number, top: number): Point {
  const area = element.parentElement!;
  const bounds = area.getBoundingClientRect();
  const size = element.getBoundingClientRect();
  const freeX = area.clientWidth - size.width;
  const freeY = area.clientHeight - size.height;
  return {
    x: freeX > 0 ? toFraction((left - bounds.left - area.clientLeft) / freeX) : 0,
    y: freeY > 0 ? toFraction((top - bounds.top - area.clientTop) / freeY) : 0,
  };
}

/** O lado dentro dos limites, numa prévia de `height` pixels de altura. */
function magnifierSide(side: number, height: number) {
  const min = Math.min(MAGNIFIER_MIN_PX, height * MAGNIFIER_DEFAULT_SIZE);
  return Math.min(Math.max(side, min), height * MAGNIFIER_MAX_SIZE);
}

/** O que o ponteiro está fazendo: movendo (do ponteiro ao canto da lupa) ou puxando um canto. */
type Grab = { corner: null; offset: Point } | { corner: (typeof CORNERS)[number]; offset: Point; anchor: Point };

/**
 * Puxando um canto: o oposto (`anchor`) fica parado enquanto houver espaço; encostada na borda, a lupa é empurrada
 * para dentro (`toFraction`) e continua crescendo. Sempre quadrada e inteira dentro da prévia.
 */
function resized(element: HTMLElement, grab: Extract<Grab, { corner: object }>, pointer: Point) {
  const { corner, offset, anchor } = grab;
  const area = element.parentElement!;
  const bounds = area.getBoundingClientRect();
  const left = bounds.left + area.clientLeft;
  const top = bounds.top + area.clientTop;
  const wanted = ((pointer.x + offset.x - anchor.x) * corner.x + (pointer.y + offset.y - anchor.y) * corner.y) / 2;
  const side = magnifierSide(wanted, area.clientHeight);
  const freeX = area.clientWidth - side;
  const freeY = area.clientHeight - side;
  return {
    at: {
      x: freeX > 0 ? toFraction((anchor.x - (corner.x > 0 ? 0 : side) - left) / freeX) : 0,
      y: freeY > 0 ? toFraction((anchor.y - (corner.y > 0 ? 0 : side) - top) / freeY) : 0,
    },
    size: side / area.clientHeight,
  };
}

/**
 * A mira ampliada até caber inteira. No lugar padrão fica à direita, entre a telemetria e as armas, sem tapar nenhuma
 * peça do HUD; a pessoa pode arrastá-la (ou usar as setas) para qualquer ponto da prévia, mudar o tamanho pelos cantos
 * (ou com + e -), e duplo clique a devolve. Só este componente redesenha enquanto isso: a cena e o canvas da mira
 * continuam como estão.
 */
export function Magnifier({
  config,
  source,
  sourceSize: { width, height },
}: {
  config: Config;
  source: RefObject<HTMLCanvasElement | null>;
  sourceSize: CanvasSize;
}) {
  const { t } = useTranslation("games");
  const saved = useSettings((s) => s.magnifierAt);
  const savedSize = useSettings((s) => s.magnifierSize);
  const set = useSettings((s) => s.set);
  const [dragged, setDragged] = useState<{ at: Point; size: number | null } | null>(null);
  const grab = useRef<Grab | null>(null);
  /** O canto sendo puxado: o cursor dele vale durante o arrasto (o ponteiro fica capturado pelo botão). */
  const [pulling, setPulling] = useState<(typeof CORNERS)[number] | null>(null);
  const at = dragged?.at ?? saved;
  const size = dragged ? dragged.size : savedSize;

  const lens = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState(MAGNIFIER_CONTENT);
  useEffect(() => {
    const observer = new ResizeObserver(([entry]) => setShown(entry.contentRect.width));
    observer.observe(lens.current!);
    return () => observer.disconnect();
  }, []);
  // Um pixel de canvas por pixel da tela, em número par para o centro cair na grade.
  const dpr = window.devicePixelRatio;
  const side = Math.max(2, 2 * Math.floor((shown * dpr) / 2 + 0.01));
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const ctx = canvas.current?.getContext("2d");
    if (!ctx || !source.current) return;
    const fit = magnifierZoom(config, side * 2) / 2;
    const zoom = fit >= 1 ? Math.floor(fit) : fit;
    ctx.clearRect(0, 0, side, side);
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(
      source.current,
      side / 2 - Math.floor(width / 2) * zoom,
      side / 2 - Math.floor(height / 2) * zoom,
      width * zoom,
      height * zoom,
    );
  }, [config, source, width, height, side]);

  const end = () => {
    grab.current = null;
    if (dragged) set({ magnifierAt: dragged.at, magnifierSize: dragged.size });
    setDragged(null);
    setPulling(null);
  };

  const style: CSSProperties = {};
  if (at) {
    // O deslocamento é na medida da própria lupa: a fração vale em qualquer tamanho e proporção.
    Object.assign(style, {
      left: `${at.x * 100}%`,
      top: `${at.y * 100}%`,
      right: "auto",
      transform: `translate(${-at.x * 100}%, ${-at.y * 100}%)`,
    });
  }
  if (size !== null) {
    // Os limites ficam no CSS: continuam valendo quando a janela muda, sem medir nada.
    style.height = `clamp(min(${MAGNIFIER_MIN_PX}px, ${MAGNIFIER_DEFAULT_SIZE * 100}%), ${size * 100}%, ${MAGNIFIER_MAX_SIZE * 100}%)`;
    style.maxHeight = "none";
  }
  if (pulling) style.cursor = pulling.x === pulling.y ? "nwse-resize" : "nesw-resize";

  return (
    <button
      ref={lens}
      type="button"
      className="absolute top-[1%] right-[1%] aspect-square h-[26%] max-h-24 cursor-grab touch-none overflow-hidden rounded-md border bg-game-preview outline-none select-none focus-visible:ring-3 focus-visible:ring-ring active:cursor-grabbing"
      style={style}
      data-testid="magnifier"
      aria-label={t("setup.preview.magnifier")}
      aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight Plus - Home"
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        const box = event.currentTarget.getBoundingClientRect();
        const index = (event.target as HTMLElement).dataset.corner;
        const corner = index === undefined ? null : CORNERS[Number(index)];
        if (corner) {
          grab.current = {
            corner,
            offset: {
              x: (corner.x > 0 ? box.right : box.left) - event.clientX,
              y: (corner.y > 0 ? box.bottom : box.top) - event.clientY,
            },
            anchor: { x: corner.x > 0 ? box.left : box.right, y: corner.y > 0 ? box.top : box.bottom },
          };
          setPulling(corner);
        } else {
          grab.current = { corner, offset: { x: event.clientX - box.left, y: event.clientY - box.top } };
        }
        event.currentTarget.setPointerCapture?.(event.pointerId);
      }}
      onPointerMove={(event) => {
        const held = grab.current;
        if (!held) return;
        const pointer = { x: event.clientX, y: event.clientY };
        setDragged(
          held.corner
            ? resized(event.currentTarget, held, pointer)
            : {
                at: magnifierFraction(event.currentTarget, pointer.x - held.offset.x, pointer.y - held.offset.y),
                size: savedSize,
              },
        );
      }}
      onPointerUp={end}
      onPointerCancel={end}
      onLostPointerCapture={end}
      onDoubleClick={() => set({ magnifierAt: null, magnifierSize: null })}
      onKeyDown={(event) => {
        // Com Ctrl, + e - são o zoom da janela.
        if (event.ctrlKey || event.metaKey || event.altKey) return;
        if (event.key === "Home") {
          event.preventDefault();
          set({ magnifierAt: null, magnifierSize: null });
          return;
        }
        const box = event.currentTarget.getBoundingClientRect();
        const step = SIZE_KEYS[event.key];
        if (step) {
          event.preventDefault();
          const areaHeight = event.currentTarget.parentElement!.clientHeight;
          if (areaHeight) {
            set({
              magnifierSize:
                magnifierSide(box.height + step * MAGNIFIER_SIZE_STEP * areaHeight, areaHeight) / areaHeight,
            });
          }
          return;
        }
        const arrow = ARROWS[event.key];
        if (!arrow) return;
        event.preventDefault();
        const from = saved ?? magnifierFraction(event.currentTarget, box.left, box.top);
        set({
          magnifierAt: {
            x: toFraction(from.x + arrow[0] * MAGNIFIER_STEP),
            y: toFraction(from.y + arrow[1] * MAGNIFIER_STEP),
          },
        });
      }}
    >
      <span className="grid size-full place-items-center">
        <canvas
          ref={canvas}
          width={side}
          height={side}
          style={{ width: side / dpr, height: side / dpr }}
          aria-hidden="true"
        />
      </span>
      {CORNERS.map((corner, index) => (
        <span
          key={index}
          data-corner={index}
          aria-hidden="true"
          className={`absolute h-[min(1rem,28%)] w-[min(1rem,28%)] before:pointer-events-none before:absolute before:size-1.5 before:border-white/60 hover:before:border-white ${corner.class}`}
        />
      ))}
    </button>
  );
}

/** Cores dos companheiros no jogo (as cores padrão do cliente). A letra é a inicial em inglês. */
const TEAMMATES = [
  { letter: "B", color: "#88cef5", at: [144, 67] },
  { letter: "Y", color: "#f1e441", at: [239, 87] },
  { letter: "O", color: "#e6802a", at: [174, 237] },
  { letter: "P", color: "#bd2c96", at: [354, 87] },
] as const;
/** A cor do próprio jogador: verde, como a marca dele no radar da captura. */
const OWN = { letter: "G", color: "#009e80" };
/** Cores dos dois times nas marcas do radar e nos cartões da contagem. */
const T_MARK = "#ffdd23";
const COUNT_COLORS = { ct: "#b5d4ee", t: "#ead18a" };
/** Vivos na cena de exemplo: diferentes, para dar para ver qual lado é qual. */
const ALIVE = { ct: 3, t: 5 };

/** Na ordem dos valores de cl_hud_color. Fora o 0, são as cores dos arquivos do jogo (csgostyles.css). */
const HUD_COLORS = [
  "#ffde7a", // 0: cor do time (terrorista, medida na captura)
  "#e8e8e8",
  "#ffffff",
  "#96c8ff",
  "#2478ff",
  "#c864ff",
  "#ff2924",
  "#ff7124",
  "#fff724",
  "#3eff24",
  "#70ffdb",
  "#ff9ccd",
  "#1da284", // 12: cor de companheiro (o verde do jogador, no tom que o HUD usa)
];
/** Brilho de raridade de uma arma sem acabamento: #6a6156 com o brilho de 1,5 que o jogo dá ao ícone selecionado. */
const STOCK_GLOW = "#9f9281";
const HUD_FONT = "Bahnschrift, 'Arial Narrow', sans-serif";
// `no-inline`: os recortes pequenos não entram no JavaScript; só são lidos quando a prévia aparece.
const FILES = import.meta.glob<string>("./hud/*.webp", { eager: true, query: "?url&no-inline", import: "default" });
const BOXES = data.sprites as unknown as Record<string, Rect>;
const RADAR = data.radar;
const [CX, CY] = RADAR.player;
/** Centro e raio do círculo do radar, medidos na captura. */
const CIRCLE = { cx: 150, cy: 150, clip: 124.4, border: 124.6 };
/** Até onde as letras dos bombsites vão antes de ficarem presas na borda. */
const RADIUS = 123;
/** Contorno do recorte do mapa, em pixels dele: deixa de fora um pedaço do radar redondo que veio junto. */
const MAP_SHAPE = "M0 0H403V410H112V322L106 319L97 305L50 277L33 220L43 193H0Z";
/** Marca do norte: ponta esquerda, ponta direita de cima e ponta de baixo. */
const NORTH = "255.7,65.6 267.4,61.6 261.2,71.7";
/** Ícone do C4 dentro do recorte `br` (canto de baixo), reaproveitado no avatar. */
const C4_ICON: Rect = [1636, 1013, 34, 43];
/** Metade do lado do radar quadrado (290) e até onde as marcas vão nele. */
const SQUARE = { half: 145, marks: 139 };
/**
 * O fundo do radar é preto com a opacidade escolhida, mas o jogo mistura as cores em espaço linear. Este expoente leva a
 * opacidade para a mistura do navegador; foi medido no recorte da captura (0,627 deixa passar 58,5% do cenário).
 */
const veil = (alpha: number) => 1 - (1 - alpha) ** 0.544;
/** Desfoque do cenário atrás do radar, medido no mesmo recorte. */
const RADAR_BLUR = 20;
/** Onde fica o ícone da arma na mão dentro do recorte `br`, sem o nome dela. */
const HELD_ICON: Rect = [1755, 770, 140, 47];
/** Sem o inventário fixo (cl_showloadout 0) sobram a arma na mão com o nome, o C4 e os pontos das granadas. */
const HELD_ONLY: Rect[] = [
  [1755, 776, 140, 62],
  [1630, 1010, 46, 46],
];
const GRENADE_DOTS = [1735, 1782, 1832, 1880];

/** Um recorte na posição em que aparece a 1920x1080. */
function Sprite({ name }: { name: string }) {
  const [x, y, width, height] = BOXES[name];
  return <image href={FILES[`./hud/${name}.webp`]} x={x} y={y} width={width} height={height} />;
}

/** Recorte usado como máscara e pintado com a cor do HUD. */
function Tinted({ name, color, shade }: { name: string; color: string; shade?: number }) {
  const [x, y, width, height] = BOXES[name];
  return (
    <>
      <mask id={`hud-${name}`} style={{ maskType: "alpha" }}>
        <Sprite name={name} />
      </mask>
      <rect
        {...{ x, y, width, height }}
        fill={color}
        mask={`url(#hud-${name})`}
        style={shade ? { filter: `brightness(${shade})` } : undefined}
      />
    </>
  );
}

/** Sombras/partes de cor fixa por baixo, partes na cor do HUD por cima. */
function Piece({ name, color }: { name: string; color: string }) {
  return (
    <>
      {BOXES[`${name}-fixed`] && <Sprite name={`${name}-fixed`} />}
      {BOXES[name] && <Tinted name={name} color={color} />}
    </>
  );
}

const move = (to: number[], from: number[]) => `translate(${to[0] - from[0]} ${to[1] - from[1]})`;

/**
 * Geometria do radar. `turn` é quanto o jogador virou, em graus, a partir da direção da captura. O mapa veio das
 * capturas; `cl_radar_scale` 0.7 é a escala em que ele foi fotografado. `overview` é o radar aberto com o placar: na
 * captura ele mostra o mapa inteiro com o norte para cima, sem seguir zoom, centralização nem rotação.
 */
export function radarGeometry(c: Config, turn: number, overview = false) {
  const zoom = overview ? 1 / RADAR.perFull : c.cl_radar_scale / 0.7;
  const turns = c.cl_radar_rotate && !overview;
  // ângulo aplicado sobre o mapa na orientação da captura; -rotation deixa o norte para cima
  const angle = turns ? -turn : -RADAR.rotation;
  /** ponto do mapa que fica em `center`, no radar */
  const origin = overview || c.cl_radar_always_centered ? RADAR.player : RADAR.center;
  const center = overview ? RADAR.fullPlayer : [CX, CY];
  /** para onde aponta a marca do jogador */
  const heading = turns ? 0 : turn - RADAR.rotation;
  const rad = (angle * Math.PI) / 180;
  const place = ([x, y]: readonly number[]) => [
    center[0] + ((x - origin[0]) * Math.cos(rad) - (y - origin[1]) * Math.sin(rad)) * zoom,
    center[1] + ((x - origin[0]) * Math.sin(rad) + (y - origin[1]) * Math.cos(rad)) * zoom,
  ];
  return { zoom, angle, origin, center, heading, place };
}

interface RadarProps {
  c: Config;
  turn: number;
  square: boolean;
  overview: boolean;
  /** posição e escala do radar na tela, para alinhar o cenário atrás dele */
  at: { x: number; y: number; scale: number };
  width: number;
}

function Radar({ c, turn, square, overview, at, width: W }: RadarProps) {
  const { zoom, angle, origin, center, heading, place } = radarGeometry(c, turn, overview);
  const me = place(RADAR.player);
  /** O que sai do radar fica preso na borda. */
  const clamp = ([x, y]: number[]) => {
    const distance = square ? Math.max(Math.abs(x - CX), Math.abs(y - CY)) : Math.hypot(x - CX, y - CY);
    const k = Math.min(1, (square ? SQUARE.marks : RADIUS - 0.5) / distance);
    return [CX + (x - CX) * k, CY + (y - CY) * k];
  };
  const shape = square
    ? { x: CIRCLE.cx - SQUARE.half, y: CIRCLE.cy - SQUARE.half, width: SQUARE.half * 2, height: SQUARE.half * 2 }
    : null;
  const area = { x: at.x - 60, y: at.y - 60, width: 300 * at.scale + 120, height: 300 * at.scale + 120 };
  const scenery = <image href={fundo} x={(W - 1920) / 2} y={0} width={1920} height={1080} />;
  return (
    <g data-testid="radar-map" data-angle={angle} data-zoom={zoom} data-square={square ? "true" : undefined}>
      <clipPath id="radar-clip">
        {shape ? <rect {...shape} /> : <circle cx={CIRCLE.cx} cy={CIRCLE.cy} r={CIRCLE.clip} />}
      </clipPath>
      <filter id="radar-blur" filterUnits="userSpaceOnUse" colorInterpolationFilters="sRGB" {...area}>
        <feGaussianBlur stdDeviation={RADAR_BLUR} />
      </filter>
      {/*
        O recorte do mapa tem restos do fundo da captura e furos na borda. A máscara desfocada junta os furos, descarta os
        pontos soltos e deixa a borda suave; a cor é estendida até ela. O mapa foi fotografado já somado ao fundo: sem a
        soma, o fundo médio sai dele (em espaço linear) e sobra o mapa puro, mais escuro.
      */}
      <filter id="radar-map-layer" x="0" y="0" width="1" height="1">
        <feComponentTransfer result="solid">
          <feFuncA type="linear" slope={3} intercept={-2} />
        </feComponentTransfer>
        <feGaussianBlur in="solid" stdDeviation={2} />
        <feComponentTransfer result="around">
          <feFuncA type="linear" slope={20} />
        </feComponentTransfer>
        <feGaussianBlur in="solid" stdDeviation={1.3} />
        <feComponentTransfer result="mask">
          <feFuncA type="linear" slope={2} intercept={-0.7} />
        </feComponentTransfer>
        <feComposite in="solid" in2="around" operator="over" />
        {!c.cl_hud_radar_map_additive && (
          <feComponentTransfer>
            <feFuncR type="linear" slope={1} intercept={-0.07} />
            <feFuncG type="linear" slope={1} intercept={-0.07} />
            <feFuncB type="linear" slope={1} intercept={-0.05} />
          </feComponentTransfer>
        )}
        <feComposite in2="mask" operator="in" />
      </filter>
      <clipPath id="radar-map-shape">
        <path d={MAP_SHAPE} transform={`translate(${RADAR.origin[0]} ${RADAR.origin[1]})`} />
      </clipPath>
      <g clipPath="url(#radar-clip)">
        {c.cl_hud_radar_blur_background && (
          <g data-testid="radar-blur" transform={`scale(${1 / at.scale}) translate(${-at.x} ${-at.y})`}>
            {/* O nítido por baixo cobre a beirada da tela, onde o desfoque fica transparente. */}
            {scenery}
            <g filter="url(#radar-blur)">{scenery}</g>
          </g>
        )}
        <rect data-testid="radar-panel" width={300} height={300} opacity={veil(c.cl_hud_radar_background_alpha)} />
        <image
          data-testid="radar-layer"
          href={FILES["./hud/radar-map.webp"]}
          x={RADAR.origin[0]}
          y={RADAR.origin[1]}
          width={RADAR.size[0]}
          height={RADAR.size[1]}
          transform={`translate(${center[0]} ${center[1]}) rotate(${angle}) scale(${zoom}) translate(${-origin[0]} ${-origin[1]})`}
          clipPath="url(#radar-map-shape)"
          filter="url(#radar-map-layer)"
        />
      </g>
      {/* A borda segue a cor do HUD. */}
      {shape ? (
        <rect {...shape} fill="none" stroke={HUD_COLORS[c.cl_hud_color]} strokeOpacity={0.7} />
      ) : (
        <>
          <circle
            cx={CIRCLE.cx}
            cy={CIRCLE.cy}
            r={CIRCLE.border}
            fill="none"
            stroke={HUD_COLORS[c.cl_hud_color]}
            strokeWidth={1.5}
            style={{ filter: "brightness(0.8)" }}
          />
          {/* marca do norte, fora do círculo */}
          <g transform={`rotate(${angle} ${CX} ${CY})`}>
            {/* Triângulo desenhado (o recorte saía serrilhado), com as medidas da captura. */}
            <polygon data-testid="north" points={NORTH} fill="#fffdf6" stroke="#3f4d66" strokeWidth={1.1} />
          </g>
        </>
      )}
      <g transform={move(clamp(place(RADAR.a)), RADAR.a)}>
        <Sprite name="letterA-fixed" />
      </g>
      <g transform={move(clamp(place(RADAR.b)), [183, 32.5])}>
        <Sprite name="letterB-fixed" />
      </g>
      {TEAMMATES.map((mate) => {
        const [x, y] = clamp(place(mate.at));
        return (
          <g key={mate.letter} data-testid="radar-teammate">
            <circle
              cx={x}
              cy={y}
              r={6.5}
              fill={c.cl_teammate_colors_show ? mate.color : T_MARK}
              stroke="rgb(0 0 0 / 0.67)"
              strokeWidth={1.5}
            />
            {c.cl_teammate_colors_show === 2 && (
              <text x={x} y={y + 3.8} textAnchor="middle" fontSize={10.5} fontWeight={600} fontFamily={HUD_FONT}>
                {mate.letter}
              </text>
            )}
          </g>
        );
      })}
      <g transform={`${move(me, [CX, CY])} rotate(${heading} ${CX} ${CY})`}>
        <Sprite name="player-fixed" />
      </g>
    </g>
  );
}
/** Nome do lugar, abaixo do radar. O recorte está em português; em inglês é escrito como texto. */
function PlaceName({ color }: { color: string }) {
  const { t, i18n } = useTranslation("games");
  if (i18n.language === "pt-BR") return <Piece name="name" color={color} />;
  return (
    <text x={69} y={320} fill={color} fontSize={19} fontWeight={700}>
      {t("setup.preview.place")}
    </text>
  );
}

function Weapons({ c, color }: { c: Config; color: string }) {
  // O brilho fica só em volta da silhueta da arma na mão; o nome, o número e as outras linhas não mudam.
  const glow = c.cl_weapon_selection_rarity_color && (
    <g
      data-testid="rarity-glow"
      style={{ filter: `drop-shadow(0 0 3px ${STOCK_GLOW}) drop-shadow(0 0 2px ${STOCK_GLOW})`.repeat(2) }}
    >
      <clipPath id="hud-held-icon">
        <rect x={HELD_ICON[0]} y={HELD_ICON[1]} width={HELD_ICON[2]} height={HELD_ICON[3]} />
      </clipPath>
      <g clipPath="url(#hud-held-icon)">
        <Tinted name="br" color={color} />
      </g>
    </g>
  );
  if (c.cl_showloadout) {
    return (
      <>
        {glow}
        <Tinted name="dim" color={color} shade={0.86} />
        <Piece name="br" color={color} />
      </>
    );
  }
  return (
    <>
      {glow}
      <clipPath id="hud-held">
        {HELD_ONLY.map(([x, y, width, height]) => (
          <rect key={y} {...{ x, y, width, height }} />
        ))}
      </clipPath>
      <g clipPath="url(#hud-held)">
        <Piece name="br" color={color} />
      </g>
      {GRENADE_DOTS.map((x) => (
        <circle key={x} cx={x} cy={1028} r={3.5} fill={color} opacity={0.6} />
      ))}
    </>
  );
}

/** Um jogador genérico no topo: silhueta neutra, a cor dele (ou a do time) na moldura e a letra. */
function Avatar({ x, player, mode, children }: AvatarProps) {
  return (
    <g data-testid={children ? "avatar" : "teammate-avatar"} transform={`translate(${x} 0)`}>
      {/* Tons médios, para o C4 amarelo aparecer sem precisar de uma caixa atrás dele. */}
      <rect y={5} width={52} height={52} fill="#343e46" />
      <circle cx={26} cy={24} r={10} fill="#5c6872" />
      <path d="M8 57 q0 -20 18 -20 q18 0 18 20 z" fill="#5c6872" />
      <rect x={1.5} y={6.5} width={49} height={49} fill="none" stroke={mode ? player.color : T_MARK} strokeWidth={3} />
      {children}
      {mode === 2 && (
        <text
          x={6}
          y={20}
          fill="#fff"
          fontSize={15}
          fontWeight={600}
          fontFamily={HUD_FONT}
          style={{ textShadow: "0 0 3px #000, 0 1px 2px #000" }}
        >
          {player.letter}
        </text>
      )}
      <rect x={-1} y={59} width={54} height={4} fill="#fff" />
    </g>
  );
}

interface AvatarProps {
  x: number;
  player: { letter: string; color: string };
  /** cl_teammate_colors_show: 0 cor do time, 1 cores, 2 cores e letras */
  mode: number;
  children?: ReactNode;
}

/** Placar do meio e, dos lados, os avatares ou os dois cartões com quantos estão vivos. */
function TopBar({ c, color }: { c: Config; color: string }) {
  const { t } = useTranslation("games");
  const count = c.cl_teamcounter_playercount_instead_of_avatars;
  const sides = [
    { id: "ct", alive: ALIVE.ct, fill: COUNT_COLORS.ct, card: 863, column: 919 },
    { id: "t", alive: ALIVE.t, fill: COUNT_COLORS.t, card: 1004, column: 961 },
  ];
  return (
    <>
      <linearGradient id="hud-column" x1={0} y1={0} x2={0} y2={1}>
        <stop stopColor="#1c2a38" stopOpacity={0.3} />
        <stop offset={1} stopColor="#1c2a38" stopOpacity={0.03} />
      </linearGradient>
      {/* O recorte traz a contagem pequena de uma partida vazia: ela fica de fora e é desenhada com a do exemplo. */}
      <clipPath id="hud-score">
        <rect x={919} y={4} width={83} height={69} />
      </clipPath>
      <g clipPath="url(#hud-score)">
        <Sprite name="top-fixed" />
      </g>
      {sides.map((side) => (
        <g key={side.id} fontFamily={HUD_FONT} fontWeight={700} textAnchor="middle" fill={side.fill}>
          <rect x={side.column} y={73} width={40} height={33} fill="url(#hud-column)" />
          {count ? (
            <g data-testid={`count-${side.id}`}>
              <rect x={side.card} y={4} width={54} height={106} fill="#000" opacity={0.72} />
              <text x={side.card + 27} y={62} fontSize={46}>
                {side.alive}
              </text>
              <text
                x={side.card + 27}
                y={88}
                fontSize={15}
                fontWeight={400}
                style={{ fontStretch: "75%", textTransform: "uppercase" }}
              >
                {t("setup.preview.alive")}
              </text>
            </g>
          ) : (
            <g data-testid={`alive-${side.id}`}>
              <circle cx={side.column + 14} cy={80.5} r={2.6} />
              <path d={`M${side.column + 11} 90 v-3 q0 -3 3 -3 q3 0 3 3 v3 z`} />
              <text x={side.column + 26} y={90} fontSize={14}>
                {side.alive}
              </text>
            </g>
          )}
        </g>
      ))}
      {!count && (
        <>
          <Avatar x={1005} player={OWN} mode={c.cl_teammate_colors_show}>
            {/* Só o C4, com transparência real: o recorte é uma máscara pintada na cor do HUD. */}
            <svg data-testid="avatar-c4" x={32} y={33} width={17} height={21} viewBox={C4_ICON.join(" ")}>
              <mask id="hud-avatar-c4" style={{ maskType: "alpha" }}>
                <Sprite name="br" />
              </mask>
              {/* Duas vezes: o recorte vem esmaecido como no inventário, e sobre o avatar precisa ficar firme. */}
              {[0, 1].map((pass) => (
                <rect
                  key={pass}
                  x={C4_ICON[0]}
                  y={C4_ICON[1]}
                  width={C4_ICON[2]}
                  height={C4_ICON[3]}
                  fill={color}
                  mask="url(#hud-avatar-c4)"
                />
              ))}
            </svg>
          </Avatar>
          {TEAMMATES.map((mate, i) => (
            <Avatar key={mate.letter} x={1061 + i * 56} player={mate} mode={c.cl_teammate_colors_show} />
          ))}
        </>
      )}
    </>
  );
}

/** Leituras de exemplo. Os limites do jogo são 100 ms de quadro, 100 ms de ping e 2% de ticks perdidos. */
const READINGS = {
  good: { frame: 9.8, fps: 144, ping: 19, up: 0, down: 0 },
  poor: { frame: 112.4, fps: 38, ping: 148, up: 3.1, down: 0 },
};
const TELEMETRY = { normal: "#e8e8e8", bad: "#ff6b63" };

const reading = (text: string, bad: boolean) => (
  <tspan fill={bad ? TELEMETRY.bad : TELEMETRY.normal} data-bad={bad || undefined}>
    {text}
  </tspan>
);

/** FPS, ping e ticks perdidos no canto de cima. No modo 1, só com o estado ruim da prévia ligado. */
function Telemetry({ c, width: W, poor }: { c: Config; width: number; poor: boolean }) {
  const { t } = useTranslation("games");
  const now = poor ? READINGS.poor : READINGS.good;
  const shown = (mode: number) => mode === 2 || (mode === 1 && poor);
  const rows = [];
  if (shown(c.cl_hud_telemetry_frametime_show)) {
    rows.push(
      <Fragment key="frame">
        {reading(t("setup.preview.frameTime", { ms: formatTenths(now.frame) }), now.frame > 100)}
        {reading(` | ${t("setup.preview.fps", { fps: formatNumber(now.fps) })}`, false)}
      </Fragment>,
    );
  }
  const ping = shown(c.cl_hud_telemetry_ping_show);
  const ticks = shown(c.cl_hud_telemetry_net_misdelivery_show);
  if (ping || ticks) {
    rows.push(
      <Fragment key="net">
        {ping && reading(t("setup.preview.ping", { ms: formatNumber(now.ping) }), now.ping > 100)}
        {ticks && reading(`${ping ? "  " : ""}↑ ${formatTenths(now.up)}%`, now.up > 2)}
        {ticks && reading(`  ↓ ${formatTenths(now.down)}%`, now.down > 2)}
      </Fragment>,
    );
  }
  if (!rows.length) return null;
  return (
    <g
      data-testid="telemetry"
      fontFamily={HUD_FONT}
      fontSize={22}
      fontWeight={700}
      textAnchor="end"
      style={{ textShadow: "0 1px 2px #000", whiteSpace: "pre" }}
    >
      {rows.map((row, i) => (
        <text key={row.key} x={W - 10} y={24 + i * 25}>
          {row}
        </text>
      ))}
    </g>
  );
}

interface HudProps {
  c: Config;
  /** largura lógica: 1080 * proporção */
  width: number;
  /** quanto o jogador virou em relação à captura, em graus */
  yaw: number;
  scoreboard: boolean;
  /** só da prévia: desempenho e rede ruins, para ver a telemetria no modo "só quando estiver ruim" */
  poor: boolean;
}
export function Hud({ c, width: W, yaw, scoreboard, poor }: HudProps) {
  const color = HUD_COLORS[c.cl_hud_color];
  const insetX = ((1 - c.safezonex) * W) / 2;
  const insetY = ((1 - c.safezoney) * 1080) / 2;
  const mid = W / 2;
  // Cada grupo escala a partir do próprio canto de ancoragem. `shift` leva a posição medida a 1920 para a tela atual.
  const anchor = (x: number, y: number, shift: number, scale = c.hud_scaling) =>
    `translate(${x} ${y}) scale(${scale}) translate(${-x} ${-y}) translate(${shift} 0)`;
  const overview = scoreboard && c.cl_radar_square_with_scoreboard;
  const square = c.cl_radar_square_always || overview;
  const radarInset = c.hud_scaling * 27 * (1 - c.cl_hud_radar_scale);
  const radarAt = { x: insetX + radarInset, y: insetY + radarInset, scale: c.hud_scaling * c.cl_hud_radar_scale };
  return (
    <>
      {/*
      No jogo este texto não tem sombra: ele é somado ao cenário (classe `additive`), e por isso clareia sobre fundos
      escuros. A cor do time já foi medida somada na captura.
    */}
      <svg
        viewBox={`0 0 ${W} 1080`}
        className="absolute inset-0 size-full"
        data-testid="place"
        aria-hidden="true"
        style={c.cl_hud_color ? { mixBlendMode: "plus-lighter" } : undefined}
      >
        <g transform={`translate(${insetX} ${insetY})`}>
          <g transform={anchor(0, 0, 0)}>
            <g transform={`translate(0 ${250 * (c.cl_hud_radar_scale - 1)})`}>
              <PlaceName color={color} />
            </g>
          </g>
        </g>
      </svg>
      <svg viewBox={`0 0 ${W} 1080`} className="absolute inset-0 size-full" data-testid="hud" aria-hidden="true">
        <linearGradient id="hud-shade" gradientUnits="userSpaceOnUse" x1={0} y1={data.shade[0][0]} x2={0} y2={1080}>
          {data.shade.map(([y, a]) => (
            <stop key={y} offset={(y - data.shade[0][0]) / (1080 - data.shade[0][0])} stopOpacity={a} />
          ))}
        </linearGradient>
        <rect x={0} y={data.shade[0][0]} width={W} height={1080 - data.shade[0][0]} fill="url(#hud-shade)" />

        <g transform={`translate(${insetX} ${insetY})`}>
          <g transform={anchor(0, 0, 0)}>
            <g transform={anchor(27, 27, 0, c.cl_hud_radar_scale)} data-testid="radar">
              <Radar c={c} turn={yaw} square={square} overview={overview} at={radarAt} width={W} />
            </g>
          </g>
        </g>

        <g transform={`translate(0 ${insetY})`}>
          <g transform={anchor(mid, 0, mid - 960)}>
            <TopBar c={c} color={color} />
          </g>
        </g>
        <g transform={`translate(${-insetX} ${insetY})`}>
          <g transform={anchor(W, 0, 0)}>
            <Telemetry c={c} width={W} poor={poor} />
          </g>
        </g>

        <g transform={`translate(${insetX} ${-insetY})`}>
          <g transform={anchor(0, 1080, 0)} data-testid="money">
            <Piece name="bl" color={color} />
          </g>
        </g>
        <g transform={`translate(0 ${-insetY})`}>
          <g transform={anchor(mid, 1080, mid - 960)} data-testid="health">
            <Piece name="bc" color={color} />
          </g>
        </g>
        <g transform={`translate(${-insetX} ${-insetY})`}>
          <g transform={anchor(W, 1080, W - 1920)} data-testid="weapons">
            <Weapons c={c} color={color} />
          </g>
        </g>
      </svg>
    </>
  );
}
