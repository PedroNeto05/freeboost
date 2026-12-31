// A cena: fundo do mapa, arma em WebGL, HUD/radar em SVG e mira em Canvas 2D. Nada anima sozinho: cada camada só
// redesenha quando um valor ou o tamanho muda.
import { Minimize } from "lucide-react";
import { type Ref, useCallback, useEffect, useImperativeHandle, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import fundo from "./ak/fundo.webp?no-inline";
import type { Config } from "./config";
import { Crosshair, Hud, Magnifier } from "./overlay";
import { scaleCrosshair } from "./resolution";

export const SCREENS = {
  "16:9": { width: 1920, height: 1080, stretch: false },
  "4:3": { width: 1440, height: 1080, stretch: false },
  stretched: { width: 1280, height: 960, stretch: true },
};
export type PreviewScreen = keyof typeof SCREENS;

/** Escolha da proporção: `lg` na barra abaixo da prévia, `sm` (botões juntos) nos controles da tela cheia. */
export function ScreenToggle({
  screen,
  onChange,
  size,
}: {
  screen: PreviewScreen;
  onChange?: (screen: PreviewScreen) => void;
  size: "sm" | "lg";
}) {
  const { t } = useTranslation("games");
  const large = size === "lg";
  return (
    <ToggleGroup
      type="single"
      variant="outline"
      size={size}
      spacing={large ? 2 : 0}
      className={large ? "justify-center" : undefined}
      aria-label={t("setup.preview.screen")}
      value={screen}
      onValueChange={(next) => next && onChange?.(next as PreviewScreen)}
    >
      {(Object.keys(SCREENS) as PreviewScreen[]).map((name) => (
        <ToggleGroupItem key={name} value={name} className={large ? "px-4 text-base" : undefined}>
          {name === "stretched" ? t("setup.preview.stretched") : name}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}

type ViewmodelModule = typeof import("./viewmodel");
type Viewmodel = ReturnType<ViewmodelModule["createViewmodel"]>;

/**
 * O canvas WebGL é criado e descartado aqui, para soltar o contexto ao sair da tela. O módulo (ogl e a geometria da
 * arma) e as imagens dela só são carregados quando a prévia aparece.
 */
function useViewmodel(config: Config, width: number, height: number) {
  const host = useRef<HTMLDivElement>(null);
  const [viewmodel, setViewmodel] = useState<Viewmodel | null>(null);
  /** Imagem parada: sem WebGL, ou enquanto o contexto está perdido. */
  const [still, setStill] = useState<ViewmodelModule["STILL"] | null>(null);
  const [generation, setGeneration] = useState(0);

  useEffect(() => {
    let cancelled = false;
    let made: Viewmodel | undefined;
    const canvas = document.createElement("canvas");
    canvas.className = "absolute inset-0 size-full";
    canvas.setAttribute("aria-hidden", "true");
    canvas.dataset.generation = String(generation); // um canvas novo a cada contexto recuperado
    let fallback: ViewmodelModule["STILL"] | null = null;
    const lost = (event: Event) => {
      event.preventDefault(); // sem isto o navegador nunca devolve o contexto
      canvas.hidden = true;
      setStill(fallback);
    };
    const restored = () => setGeneration((n) => n + 1);
    canvas.addEventListener("webglcontextlost", lost);
    canvas.addEventListener("webglcontextrestored", restored);

    void import("./viewmodel").then((module) => {
      if (cancelled) return;
      fallback = module.STILL;
      try {
        made = module.createViewmodel(canvas);
      } catch {
        setStill(fallback);
        return;
      }
      host.current?.append(canvas);
      setStill(null);
      setViewmodel(made);
    });

    return () => {
      cancelled = true;
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.removeEventListener("webglcontextrestored", restored);
      made?.dispose();
      canvas.remove();
      setViewmodel(null);
    };
  }, [generation]);

  useEffect(() => {
    if (width && height) viewmodel?.resize(width, height);
  }, [viewmodel, width, height]);
  useEffect(() => {
    viewmodel?.update({
      fov: config.viewmodel_fov,
      x: config.viewmodel_offset_x,
      y: config.viewmodel_offset_y,
      z: config.viewmodel_offset_z,
      left: config.cl_prefer_lefthanded,
    });
  }, [viewmodel, config]);

  return { host, still };
}

interface PreviewProps {
  ref?: Ref<PreviewHandle>;
  active?: boolean;
  config: Config;
  screen: PreviewScreen;
  onScreenChange?: (screen: PreviewScreen) => void;
  yaw: number;
  scoreboard: boolean;
  poor: boolean;
  /** `cl_crosshair_screen_height` do arquivo importado (não provado no jogo): a mira é escalada por `h / altura`. */
  authoredHeight?: number;
  magnifier: boolean;
  /** avisa quando a arma vira imagem parada (sem WebGL) ou volta a responder */
  onStillWeapon?: (still: boolean) => void;
}

export interface PreviewHandle {
  enterFullscreen: (trigger: HTMLButtonElement) => void;
}

function exitFullscreen(frame: HTMLDivElement) {
  if (document.fullscreenElement === frame) void document.exitFullscreen().catch(() => {});
}

export function Preview({
  ref,
  active = true,
  config,
  screen,
  onScreenChange,
  yaw,
  scoreboard,
  poor,
  authoredHeight,
  magnifier,
  onStillWeapon,
}: PreviewProps) {
  const { t } = useTranslation("games");
  const stretch = screen === "stretched";
  const aspect = screen === "16:9" ? 16 / 9 : 4 / 3;
  const gameSize = SCREENS[screen];
  const crosshair = useRef<HTMLCanvasElement>(null);
  const crosshairConfig = useMemo(
    () => scaleCrosshair(config, gameSize.height, authoredHeight),
    [config, gameSize.height, authoredHeight],
  );
  // Esticado: desenha em 4:3 e estica a imagem inteira para 16:9, como o monitor faz.
  const shown = stretch ? 16 / 9 : aspect;
  const frame = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const controls = useRef<HTMLDivElement>(null);
  const pointerOverControls = useRef(false);
  const exitButton = useRef<HTMLButtonElement>(null);
  const hideTimer = useRef<number>(undefined);
  const [fullscreen, setFullscreen] = useState(false);
  const [controlsVisible, setControlsVisible] = useState(false);
  const [display, setDisplay] = useState({ width: 0, height: 0 });
  const [boxWidth, setBoxWidth] = useState(0);

  useImperativeHandle(
    ref,
    () => ({
      enterFullscreen(button) {
        trigger.current = button;
        void frame.current?.requestFullscreen?.().catch(() => {});
      },
    }),
    [],
  );

  const revealControls = useCallback(() => {
    if (document.fullscreenElement !== frame.current) return;
    window.clearTimeout(hideTimer.current);
    setControlsVisible(true);
    hideTimer.current = window.setTimeout(() => {
      if (!pointerOverControls.current && !controls.current?.querySelector(":focus-visible")) {
        setControlsVisible(false);
      }
    }, 2000);
  }, []);

  useEffect(() => {
    const element = frame.current!;
    const changed = () => {
      const entered = document.fullscreenElement === element;
      setFullscreen(entered);
      if (entered) {
        if (!active) exitFullscreen(element);
        else revealControls();
      } else {
        window.clearTimeout(hideTimer.current);
        pointerOverControls.current = false;
        setControlsVisible(false);
        if (active) trigger.current?.focus({ preventScroll: true });
        trigger.current = null;
      }
    };
    const keepFocus = (event: KeyboardEvent) => {
      if (event.key === "Tab" && document.fullscreenElement === element) {
        event.preventDefault();
        revealControls();
        const block = controls.current;
        // The roving ToggleGroup is one tab stop. Radix handles arrows within it.
        const ratio = block?.querySelector<HTMLButtonElement>('[role="radio"][aria-checked="true"]');
        const focused = document.activeElement;
        const goToExit = block?.contains(focused) ? focused !== exitButton.current : event.shiftKey;
        const next = goToExit ? exitButton.current : ratio;
        (next ?? exitButton.current)?.focus({ preventScroll: true });
      }
    };
    document.addEventListener("fullscreenchange", changed);
    document.addEventListener("keydown", keepFocus);
    if (!active) exitFullscreen(element);
    return () => {
      document.removeEventListener("fullscreenchange", changed);
      document.removeEventListener("keydown", keepFocus);
    };
  }, [active, revealControls]);

  useEffect(() => {
    const element = frame.current!;
    return () => {
      window.clearTimeout(hideTimer.current);
      exitFullscreen(element);
    };
  }, []);

  useEffect(() => {
    const element = frame.current;
    if (!element) return;
    const observer = new ResizeObserver(([entry]) => {
      if (document.fullscreenElement === element) {
        const pixels = entry.devicePixelContentBoxSize?.[0];
        setDisplay({
          width: pixels?.inlineSize ?? Math.round(entry.contentRect.width * window.devicePixelRatio),
          height: pixels?.blockSize ?? Math.round(entry.contentRect.height * window.devicePixelRatio),
        });
        return;
      }
      setBoxWidth(Math.round(entry.contentRect.width));
    });
    observer.observe(element, { box: "device-pixel-content-box" });
    return () => observer.disconnect();
  }, []);
  const dpr = window.devicePixelRatio;
  // Encaixa a cena e alinha seu canto à grade de pixels físicos, inclusive com faixas pretas.
  const pixelHeight = Math.min(display.height, Math.round(display.width / shown));
  const pixelWidth = Math.min(display.width, Math.round(pixelHeight * shown));
  const height = fullscreen ? pixelHeight / dpr : Math.round(boxWidth / shown);
  const shownWidth = fullscreen ? pixelWidth / dpr : boxWidth;
  const width = stretch ? (fullscreen ? height * aspect : Math.round(height * aspect)) : shownWidth;
  const { host, still } = useViewmodel(config, width, height);
  const isStill = still !== null;
  useEffect(() => onStillWeapon?.(isStill), [onStillWeapon, isStill]);

  const logicalWidth = 1080 * aspect;
  const stretchedStyle = stretch && width ? { width, height, transform: `scaleX(${shownWidth / width})` } : undefined;
  const fullscreenStyle = {
    width: shownWidth,
    height,
    left: Math.floor((display.width - pixelWidth) / 2) / dpr,
    top: Math.floor((display.height - pixelHeight) / 2) / dpr,
  };

  return (
    <div
      ref={frame}
      data-testid="preview"
      className={
        fullscreen
          ? "size-full overflow-hidden border-0 bg-black"
          : "@container relative mx-auto w-full overflow-hidden rounded-lg border bg-game-preview"
      }
      style={
        fullscreen
          ? { cursor: controlsVisible ? undefined : "none" }
          : { aspectRatio: shown, maxWidth: `calc(var(--preview-max, 100vh) * ${shown})` }
      }
      onPointerMove={fullscreen ? revealControls : undefined}
    >
      <div
        role="img"
        aria-label={t("setup.preview.label")}
        className="absolute top-0 left-0 isolate size-full origin-top-left"
        style={fullscreen ? fullscreenStyle : stretchedStyle}
      >
        <div className="absolute inset-0 size-full origin-top-left" style={fullscreen ? stretchedStyle : undefined}>
          <img src={fundo} alt="" className="absolute inset-0 size-full object-cover" />
          <div ref={host} />
          {still && (
            <img
              src={still.url}
              alt=""
              data-testid="preview-still"
              className="absolute"
              style={{
                left: `${((logicalWidth / 2 + (config.cl_prefer_lefthanded ? 960 - still.x - still.w : still.x - 960)) / logicalWidth) * 100}%`,
                top: `${(still.y / 1080) * 100}%`,
                width: `${(still.w / logicalWidth) * 100}%`,
                height: `${(still.h / 1080) * 100}%`,
                transform: config.cl_prefer_lefthanded ? "scaleX(-1)" : undefined,
              }}
            />
          )}
          <Hud c={config} width={logicalWidth} yaw={yaw} scoreboard={scoreboard} poor={poor} />
        </div>
        <Crosshair ref={crosshair} config={crosshairConfig} size={gameSize} />
      </div>
      {magnifier && !fullscreen && <Magnifier config={crosshairConfig} source={crosshair} sourceSize={gameSize} />}
      {fullscreen && (
        <div
          ref={controls}
          className="absolute top-3 right-3 flex items-center gap-2 rounded-lg border bg-background p-1.5 text-foreground shadow-md"
          style={controlsVisible ? undefined : { opacity: 0, pointerEvents: "none" }}
          onFocus={revealControls}
          onBlur={revealControls}
          onPointerEnter={() => {
            pointerOverControls.current = true;
            revealControls();
          }}
          onPointerLeave={() => {
            pointerOverControls.current = false;
            revealControls();
          }}
        >
          <ScreenToggle screen={screen} onChange={onScreenChange} size="sm" />
          <Button
            ref={exitButton}
            type="button"
            variant="secondary"
            size="icon-sm"
            aria-label={t("setup.preview.exitFullscreen")}
            title={t("setup.preview.exitFullscreen")}
            onClick={() => exitFullscreen(frame.current!)}
          >
            <Minimize />
          </Button>
        </div>
      )}
    </div>
  );
}
