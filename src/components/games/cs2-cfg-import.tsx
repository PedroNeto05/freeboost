import { useQuery } from "@tanstack/react-query";
import { FileUp, TriangleAlert, X } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { Cs2CfgNotices } from "@/components/games/cs2-cfg-notices";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { CFG_MAX_BYTES, CfgError, type CfgImport, type CfgSetting, readCfg } from "@/lib/cs2-cfg";
import { queries } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { StatusMessage } from "@/components/layout/status-message";

export type LoadedCfg = CfgImport & { fileName: string };

type ImportError = "notCfg" | "tooLarge" | "utf16" | "binary" | "readFailed" | "oneFile";

interface Props {
  /** The settings the screen shows. */
  settings: readonly CfgSetting[];
  file: LoadedCfg | null;
  /** New file (the screen should show `file.values`) or `null` when removed (back to defaults). */
  onChange: (file: LoadedCfg | null) => void;
  /** The screen holds changes to the imported file that a new one, or removing it, would discard. */
  changed?: boolean;
  /** The screen is the one on display: a file dropped anywhere on the window is imported. */
  active?: boolean;
  /** Onde desenhar a área fora do fluxo da aba (`null` enquanto o lugar não existe). */
  slot?: HTMLElement | null;
}

export function Cs2CfgImport({ settings, file, onChange, changed = false, active = true, slot }: Props) {
  // O que espera confirmação: o arquivo novo, ou `null` para remover. Fica depois de fechar, para o texto não
  // trocar durante a animação de saída.
  const [pending, setPending] = useState<LoadedCfg | null>(null);
  const [asking, setAsking] = useState(false);
  const { t } = useTranslation("games");
  const input = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<ImportError | null>(null);
  const [dragging, setDragging] = useState(false);
  // Windows blocks dropping files from Explorer onto an app running as administrator: don't offer it.
  const { data: isAdmin } = useQuery(queries.isAdmin);

  // Trocar ou remover por cima de mudanças feitas na tela pede confirmação.
  const apply = (next: LoadedCfg | null) => {
    if (!changed) return onChange(next);
    setPending(next);
    setAsking(true);
  };

  const load = async (files: ArrayLike<File>) => {
    if (files.length === 0) return;
    if (files.length > 1) return setError("oneFile");
    const picked = files[0];
    if (picked.name.length <= 4 || !/\.cfg$/i.test(picked.name)) return setError("notCfg");
    if (picked.size > CFG_MAX_BYTES) return setError("tooLarge");
    try {
      const imported = readCfg(new Uint8Array(await picked.arrayBuffer()), settings);
      setError(null);
      const next = { ...imported, fileName: picked.name };
      apply(next);
    } catch (cause) {
      // `invalidValue` only happens on export.
      setError(cause instanceof CfgError && cause.code !== "invalidValue" ? cause.code : "readFailed");
    }
  };

  const id = useId();
  const main = file ? file.fileName : t(isAdmin === false ? "cfgFile.import.pick" : "cfgFile.import.pickOnly");

  // Arquivo arrastado sobre a janela, com a tela aberta: a tela toda recebe. Só arquivos: a lupa, os controles
  // deslizantes e a seleção de texto não passam por aqui. O caminho é o mesmo do clique.
  const drop = useRef(load);
  useEffect(() => {
    drop.current = load;
  });
  useEffect(() => {
    if (!active) return;
    const files = (event: DragEvent) => event.dataTransfer?.types.includes("Files") === true;
    const over = (event: DragEvent) => {
      if (!files(event)) return;
      event.preventDefault();
      event.dataTransfer!.dropEffect = "copy";
      setDragging(true);
    };
    // Sem `relatedTarget` o ponteiro saiu da janela (ou o arraste foi cancelado); entre filhos ele existe.
    const leave = (event: DragEvent) => {
      if (!event.relatedTarget) setDragging(false);
    };
    const dropped = (event: DragEvent) => {
      if (!files(event)) return;
      event.preventDefault();
      setDragging(false);
      void drop.current(event.dataTransfer!.files);
    };
    const cancel = (event: KeyboardEvent) => {
      if (event.key === "Escape") setDragging(false);
    };
    const listeners = [
      ["dragenter", over],
      ["dragover", over],
      ["dragleave", leave],
      ["drop", dropped],
      ["keydown", cancel],
    ] as const;
    // Na captura: antes da proteção global, que recusa arquivos soltos fora de uma área.
    for (const [type, listener] of listeners) window.addEventListener(type, listener as EventListener, true);
    return () => {
      for (const [type, listener] of listeners) window.removeEventListener(type, listener as EventListener, true);
      setDragging(false);
    };
  }, [active]);

  const compact = slot !== undefined;
  const zone = (
    <div data-testid="cfg-zone" className="flex items-stretch gap-2">
      <Button
        type="button"
        variant="outline"
        data-dragging={dragging || undefined}
        aria-label={file ? t("cfgFile.import.replace", { name: file.fileName }) : undefined}
        aria-labelledby={file ? undefined : `${id}-main`}
        aria-describedby={`${id}-detail`}
        className={cn(
          "h-auto min-w-0 flex-1 flex-col border-dashed whitespace-normal hover:border-primary hover:bg-muted data-dragging:border-primary data-dragging:bg-primary/20 data-dragging:ring-2 data-dragging:ring-primary dark:data-dragging:bg-primary/20",
          // Ao lado das abas: até 56px, sem gastar altura da prévia.
          compact
            ? "max-h-14 min-h-12 gap-0 px-3 py-1 text-sm leading-tight"
            : "min-h-15 gap-0.5 px-4 py-2 text-[15px]",
        )}
        onClick={() => input.current?.click()}
      >
        <span id={`${id}-main`} className="flex max-w-full items-center gap-2">
          <FileUp aria-hidden="true" />
          <span className="min-w-0 break-words" title={file?.fileName}>
            {main}
          </span>
        </span>
        <span
          id={`${id}-detail`}
          className={cn(
            "flex flex-wrap items-center justify-center gap-x-3 text-[13px] leading-snug font-normal text-muted-foreground",
            compact && "@max-[22rem]/import:sr-only",
          )}
        >
          {file ? (
            <>
              <span className={cn(compact && "@max-[34rem]/import:sr-only")}>
                {t("cfgFile.import.found", { count: file.read.length })}
              </span>
              {file.otherLines > 0 && (
                <span className={cn(compact && "@max-[34rem]/import:sr-only")}>
                  {t("cfgFile.import.kept", { count: file.otherLines })}
                </span>
              )}
              {file.missing.length > 0 && (
                <span className="text-foreground">
                  <TriangleAlert aria-hidden="true" className="mr-1 inline size-3.5 align-[-2px] text-warning" />
                  {t("cfgFile.import.missing", { count: file.missing.length })}
                </span>
              )}
            </>
          ) : (
            <span>{t("cfgFile.import.none")}</span>
          )}
        </span>
      </Button>
      {file && (
        <Button
          type="button"
          variant="ghost"
          className="h-auto self-stretch"
          title={t("cfgFile.import.remove")}
          onClick={() => {
            setError(null);
            apply(null);
          }}
        >
          <X />{" "}
          <span className={cn(compact ? "sr-only" : "@max-[640px]/setup:sr-only")}>{t("cfgFile.import.remove")}</span>
        </Button>
      )}
    </div>
  );

  return (
    // Com a área na linha das abas, aqui só sobram erros e avisos, quando existem.
    <div className={cn("flex flex-col gap-2", compact && !error && !file?.notices.length && "hidden")}>
      {/* A área inteira é o botão; as ações do arquivo ficam ao lado, fora dele. */}
      {slot === undefined ? zone : slot && createPortal(zone, slot)}
      <input
        ref={input}
        type="file"
        accept=".cfg"
        className="hidden"
        data-testid="cfg-input"
        onChange={(event) => {
          const files = Array.from(event.target.files ?? []);
          // Picking the same file again must fire a change.
          event.target.value = "";
          void load(files);
        }}
      />
      {dragging &&
        createPortal(
          <div data-testid="drop-layer" className="pointer-events-none fixed inset-0 z-50 bg-background/85 p-4">
            <div className="flex size-full flex-col items-center justify-center gap-3 rounded-xl border-2 border-dashed border-primary bg-primary/10 text-lg font-medium text-foreground">
              <FileUp aria-hidden="true" className="size-8 text-primary" />
              {t("cfgFile.import.dropHere")}
            </div>
          </div>,
          document.body,
        )}
      <ConfirmDialog
        open={asking}
        onOpenChange={setAsking}
        title={t(`cfgFile.import.confirm.${pending ? "title" : "removeTitle"}`)}
        description={
          pending
            ? t("cfgFile.import.confirm.description", { name: pending.fileName })
            : t("cfgFile.import.confirm.removeDescription")
        }
        cancelLabel={t("cfgFile.import.confirm.cancel")}
        confirmLabel={t(`cfgFile.import.confirm.${pending ? "action" : "removeAction"}`)}
        onConfirm={() => onChange(pending)}
      />

      {error && (
        <StatusMessage role="alert" tone="error">
          {t(`cfgFile.import.errors.${error}`)}
        </StatusMessage>
      )}
      {file && <Cs2CfgNotices notices={file.notices} />}
    </div>
  );
}
