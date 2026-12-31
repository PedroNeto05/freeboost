import { Maximize, RotateCcw, Undo2 } from "lucide-react";
import { useLayoutEffect, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Cs2CfgExport } from "@/components/games/cs2-cfg-export";
import { Cs2CfgImport } from "@/components/games/cs2-cfg-import";
import { Cs2SetupControls } from "@/components/games/cs2-setup-controls";
import { Button } from "@/components/ui/button";
import { authoredScreenHeight, cfgSettings } from "@/previa/config";
import { Preview, type PreviewHandle, ScreenToggle } from "@/previa/preview";
import { cn } from "@/lib/utils";
import { useCs2Setup } from "@/stores/cs2-setup";
import { useNavigation } from "@/stores/navigation";

const SETTINGS = cfgSettings();
const markStillWeapon = (stillWeapon: boolean) => useCs2Setup.getState().setView({ stillWeapon });

/** Aba "Mira e HUD": importar a CFG, mexer vendo a prévia e exportar uma CFG nova. */
export function Cs2Setup({ importSlot }: { importSlot?: HTMLElement | null }) {
  const { t } = useTranslation("games");
  const {
    values,
    file,
    touched,
    screen,
    yaw,
    scoreboard,
    poor,
    group,
    load,
    restoreDefaults,
    restoreImported,
    setView,
  } = useCs2Setup();
  // As telas visitadas ficam montadas: só a que está à vista recebe o arquivo arrastado.
  const onScreen = useNavigation((s) => s.page === "cs2");
  const authoredHeight = useMemo(() => (file ? authoredScreenHeight(file.bytes) : undefined), [file]);

  // Os botões ficam numa linha quando cabem e quebram quando não: a prévia reserva a altura que a barra tem de fato.
  const actionBar = useRef<HTMLDivElement>(null);
  const preview = useRef<PreviewHandle>(null);
  useLayoutEffect(() => {
    const bar = actionBar.current!;
    const observer = new ResizeObserver(() =>
      bar.parentElement!.style.setProperty("--action-bar", ` ${bar.offsetHeight}px`),
    );
    observer.observe(bar);
    return () => observer.disconnect();
  }, []);

  return (
    <div className="@container/setup flex flex-1 flex-col gap-1.5">
      <Cs2CfgImport
        settings={SETTINGS}
        file={file}
        onChange={load}
        changed={file !== null && touched.size > 0}
        active={onScreen}
        slot={importSlot}
      />

      {/*
        Lado a lado, o limite da imagem reserva a altura da barra de botões e 1rem de respiros.
        Empilhada, a prévia mantém uma altura própria e o painel pode avançar na rolagem da página.
      */}
      <div className="grid min-h-45 flex-1 grid-rows-[auto_minmax(min-content,1fr)] gap-2 @min-[40rem]/setup:[container-type:size] @min-[40rem]/setup:grid-cols-[minmax(0,1fr)_18rem] @min-[40rem]/setup:grid-rows-[minmax(0,1fr)] @min-[40rem]/setup:gap-3 @min-[62.5rem]/setup:grid-cols-[minmax(0,1fr)_22.5rem] @min-[62.5rem]/setup:gap-4 @7xl/setup:grid-cols-[minmax(0,1fr)_28rem]">
        <div
          data-testid="preview-column"
          className="@container/preview-column flex min-w-0 flex-col gap-2 self-start py-1 [--preview-max:max(8rem,min(calc(100svh-23.5rem),max(min(40svh,calc(100svh-25.5rem)),calc(200svh-70rem))))] @min-[40rem]/setup:[--preview-max:calc(100cqh-var(--action-bar,3rem)-1rem)]"
        >
          <Preview
            ref={preview}
            active={onScreen}
            config={values}
            screen={screen}
            onScreenChange={(next) => setView({ screen: next })}
            yaw={yaw}
            scoreboard={scoreboard}
            poor={poor}
            authoredHeight={authoredHeight}
            magnifier={group === "crosshair"}
            onStillWeapon={markStillWeapon}
          />
          <div
            ref={actionBar}
            data-testid="action-bar"
            className="@container/action-bar mx-auto w-full"
            // A largura da imagem em 16:9, também no 4:3: os botões não mudam de lugar ao trocar a proporção.
            style={{ maxWidth: `calc(var(--preview-max, 100vh) * ${16 / 9})` }}
          >
            <div
              className={cn(
                "flex flex-wrap justify-center gap-2 **:data-[slot=button]:h-11 **:data-[slot=dialog-trigger]:h-11",
                // Nas pontas a partir da largura em que os dois grupos cabem numa linha.
                file ? "@min-[47rem]/action-bar:justify-between" : "@min-[37rem]/action-bar:justify-between",
              )}
            >
              <div data-testid="preview-actions" className="flex shrink-0 items-center gap-2">
                <ScreenToggle screen={screen} onChange={(next) => setView({ screen: next })} size="lg" />
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  aria-label={t("setup.preview.fullscreen")}
                  title={t("setup.preview.fullscreen")}
                  onClick={(event) => preview.current?.enterFullscreen(event.currentTarget)}
                >
                  <Maximize />
                </Button>
              </div>
              <div data-testid="cfg-actions" className="flex shrink-0 items-center gap-2">
                <Button
                  type="button"
                  variant="outline"
                  aria-label={t("setup.restoreDefaults")}
                  title={t("setup.restoreDefaults")}
                  onClick={restoreDefaults}
                >
                  <RotateCcw />
                  <span className="hidden @min-[37rem]/preview-column:inline @min-[60rem]/preview-column:hidden">
                    {t("setup.restoreDefaultsShort")}
                  </span>
                  <span className="hidden @min-[60rem]/preview-column:inline">{t("setup.restoreDefaults")}</span>
                </Button>
                {file && (
                  <Button
                    type="button"
                    variant="outline"
                    aria-label={t("setup.restoreImported")}
                    title={t("setup.restoreImported")}
                    onClick={restoreImported}
                  >
                    <Undo2 />
                    <span className="hidden @min-[37rem]/preview-column:inline @min-[60rem]/preview-column:hidden">
                      {t("setup.restoreImportedShort")}
                    </span>
                    <span className="hidden @min-[60rem]/preview-column:inline">{t("setup.restoreImported")}</span>
                  </Button>
                )}
                <Cs2CfgExport settings={SETTINGS} file={file} values={values} touched={touched} />
              </div>
            </div>
          </div>
        </div>

        <Cs2SetupControls />
      </div>
    </div>
  );
}
