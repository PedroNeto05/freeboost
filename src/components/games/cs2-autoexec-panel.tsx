import { useId } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Label } from "@/components/ui/label";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import { cs2AutoexecQuery, invalidate, mutationKeys } from "@/lib/queries";
import type { Cs2AutoexecStatus } from "@/lib/types";
import { StatusMessage } from "@/components/layout/status-message";

interface Props {
  /** CFG name already validated by the launch options field. */
  name: string;
  status: Cs2AutoexecStatus | undefined;
  /** Error of the status read, if any. */
  readError: unknown;
  onCheckAgain: () => void;
  create: boolean;
  onCreateChange: (create: boolean) => void;
}

/** State of the CFG and of autoexec.cfg, with the explicit create/update and undo actions. */
export function Cs2AutoexecPanel({ name, status, readError, onCheckAgain, create, onCreateChange }: Props) {
  const { t } = useTranslation("games");
  const queryClient = useQueryClient();
  const createId = useId();
  const hintId = `${createId}-hint`;
  const stem = name.replace(/\.cfg$/i, "");

  const action = useMutation({
    mutationKey: mutationKeys.cs2Files,
    mutationFn: ({ kind, cfg }: { kind: "save" | "undo"; cfg: string }) =>
      kind === "save" ? api.cs2AutoexecSave(cfg) : api.cs2AutoexecUndo(cfg),
    onSuccess: (next, { kind, cfg }) => {
      queryClient.setQueryData(cs2AutoexecQuery(cfg).queryKey, next);
      void invalidate("gameBackups");
      toast.success(t(kind === "save" ? "launchOptions.autoexec.saved" : "launchOptions.autoexec.undone"));
    },
  });
  // The error belongs to the name it happened with.
  const actionError = action.variables?.cfg === name ? action.error : null;

  const hasBlock = Boolean(status?.block);
  const sameBlock = status?.block?.toLowerCase() === stem.toLowerCase();
  const self = stem.toLowerCase() === "autoexec";
  const blocked = self
    ? "selfName"
    : status?.blockDamaged
      ? "damaged"
      : status?.file === "unsupported"
        ? "unsupported"
        : status?.cfgRunsAutoexec
          ? "loop"
          : undefined;
  const canSave = Boolean(status?.installed && status.cfgFound && !blocked && !status.runsCfg);
  const saveLabel = hasBlock ? "updateButton" : status?.file === "exists" ? "addButton" : "createButton";

  const fileLines: ("missing" | "exists" | "createdByApp" | "addedByApp" | "blockRuns" | "runs")[] = [];
  if (status?.installed && !blocked) {
    if (hasBlock) fileLines.push(status.createdByApp ? "createdByApp" : "addedByApp");
    else if (status.file === "missing") fileLines.push("missing");
    else if (!status.runsCfg) fileLines.push("exists");
    if (status.runsCfg) fileLines.push("runs");
    if (hasBlock && !sameBlock) fileLines.push("blockRuns");
  }

  return (
    <div className="mt-2 flex flex-col gap-2 rounded-lg border p-3 text-sm">
      {status && !status.installed && (
        <p className="text-muted-foreground">{t("launchOptions.autoexec.notInstalled")}</p>
      )}
      {status?.installed && !self && status.cfgFound !== null && (
        <StatusMessage role="status" tone={status.cfgFound ? "success" : "warning"}>
          {t(status.cfgFound ? "launchOptions.autoexec.cfgFound" : "launchOptions.autoexec.cfgNotFound", {
            name: stem,
          })}
        </StatusMessage>
      )}
      {status?.cfgHasUnbindall && <StatusMessage tone="warning">{t("launchOptions.autoexec.unbindall")}</StatusMessage>}

      <div className="flex items-start gap-2">
        <Checkbox
          id={createId}
          checked={create}
          onCheckedChange={(state) => onCreateChange(state === true)}
          aria-describedby={hintId}
          className="mt-0.5"
        />
        <div className="min-w-0 flex-1">
          <Label htmlFor={createId} className="cursor-pointer">
            {t("launchOptions.autoexec.create")}
          </Label>
          <p id={hintId} className="mt-1 text-muted-foreground">
            {t("launchOptions.autoexec.createHint")}
          </p>
        </div>
      </div>

      {/* A block already written stays visible (and undoable) with the box unticked. */}
      {(create || hasBlock || status?.blockDamaged) && (
        <>
          {fileLines.map((line) => (
            <p key={line} className="text-muted-foreground">
              {t(`launchOptions.autoexec.${line}`, { name: line === "blockRuns" ? (status?.block ?? "") : stem })}
            </p>
          ))}
          {blocked && (
            <StatusMessage role="alert" tone="error">
              {t(`launchOptions.autoexec.${blocked}`, { name: stem })}
            </StatusMessage>
          )}
          <div className="flex flex-wrap gap-2">
            {create && !status?.runsCfg && (
              <Button
                type="button"
                disabled={!canSave || action.isPending}
                onClick={() => action.mutate({ kind: "save", cfg: name })}
              >
                {t(`launchOptions.autoexec.${saveLabel}`)}
              </Button>
            )}
            {hasBlock && (
              <Button
                type="button"
                variant="outline"
                disabled={action.isPending}
                onClick={() => action.mutate({ kind: "undo", cfg: name })}
              >
                {t("launchOptions.autoexec.undoButton")}
              </Button>
            )}
            <Button type="button" variant="ghost" onClick={onCheckAgain}>
              {t("launchOptions.autoexec.checkAgain")}
            </Button>
          </div>
        </>
      )}
      {(actionError ?? readError) != null && (
        <StatusMessage role="alert" tone="error">
          {errorMessage(actionError ?? readError)}
        </StatusMessage>
      )}
    </div>
  );
}
