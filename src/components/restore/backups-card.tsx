import { useMutation, useQuery } from "@tanstack/react-query";
import { FolderOpen, Trash2 } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { errorMessage, formatBytes, formatUnixDateTime } from "@/lib/format";
import { ErrorState } from "@/components/layout/query-states";
import { DeleteBackupButton, useDeleteBackups } from "@/components/restore/delete-backups";
import { Section, SettingsGroup } from "@/components/layout/section";
import { StatusMessage } from "@/components/layout/status-message";
import { SettingsRow } from "@/components/layout/settings-row";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import i18n from "@/lib/i18n";
import { invalidate, queries } from "@/lib/queries";
import type { BackupFolder } from "@/lib/types";

async function openFolder(folder: BackupFolder) {
  try {
    await api.restoreOpenBackupsFolder(folder);
  } catch (error) {
    toast.error(i18n.t("restore:backups.openFolderFailed"), { description: errorMessage(error) });
  }
}

function OpenFolderButton({ folder }: { folder: BackupFolder }) {
  const { t } = useTranslation("restore");
  return (
    <Button variant="outline" onClick={() => void openFolder(folder)}>
      <FolderOpen />
      {t("backups.openFolder")}
    </Button>
  );
}

const allOf = (folder: BackupFolder, list: { name: string; sizeBytes: number }[]) => ({
  folder,
  names: list.map((b) => b.name),
  bytes: list.reduce((sum, b) => sum + b.sizeBytes, 0),
});

function DeleteAllButton({ disabled, onClick }: { disabled: boolean; onClick: () => void }) {
  const { t } = useTranslation("restore");
  return (
    <Button variant="outline" disabled={disabled} onClick={onClick}>
      <Trash2 />
      {t("backups.delete.all")}
    </Button>
  );
}

export function BackupsCard() {
  return (
    <>
      <RegistryBackups />
      <GameBackups />
    </>
  );
}

/** Backups .reg do Deep Scan e da desinstalação completa (restauráveis). */
function RegistryBackups() {
  const { t } = useTranslation(["restore", "common"]);
  const backupsQuery = useQuery(queries.backups);
  const [confirmName, setConfirmName] = useState<string | null>(null);
  const remove = useDeleteBackups();

  const backups = useMemo(
    () => (backupsQuery.data ? [...backupsQuery.data].sort((a, b) => b.createdAt - a.createdAt) : undefined),
    [backupsQuery.data],
  );

  const restore = useMutation({
    mutationFn: (name: string) => api.restoreImportBackup(name),
    onSuccess: (result) => {
      if (result.ok) {
        toast.success(t("backups.restored"), { description: result.message || undefined });
        // Backups do Deep Scan devolvem entradas de inicialização (Run) e de programas (Uninstall).
        void invalidate("tweaks", "startup", "programs");
      } else {
        toast.error(t("backups.restoreFailed"), { description: result.message });
      }
    },
    onError: (error) => toast.error(t("backups.restoreFailed"), { description: errorMessage(error) }),
  });

  const deletable = backups?.filter((b) => !b.locked) ?? [];

  let content: ReactNode = null;
  if (backups && backups.length > 0) {
    content = (
      <SettingsGroup className="max-h-96 overflow-y-auto">
        {backups.map((b) => {
          const restoring = restore.isPending && restore.variables === b.name;
          return (
            <SettingsRow
              key={b.name}
              title={<span className="font-mono text-[13px] font-normal break-all">{b.name}</span>}
              description={`${formatUnixDateTime(b.createdAt)} · ${formatBytes(b.sizeBytes)}`}
              control={
                <div className="flex items-center gap-2">
                  <Button
                    variant="outline"
                    aria-label={t("backups.restoreFile", { name: b.name })}
                    onClick={() => setConfirmName(b.name)}
                    disabled={restore.isPending || remove.busy}
                  >
                    {restoring ? <Spinner aria-label={t("backups.restoringLabel")} /> : null}
                    {t("backups.restore")}
                  </Button>
                  {b.locked ? (
                    // Guarda o lugar da lixeira: "Restaurar" fica na mesma coluna em todas as linhas.
                    <span aria-hidden="true" className="size-10 shrink-0" />
                  ) : (
                    <DeleteBackupButton
                      name={b.name}
                      disabled={restore.isPending || remove.busy}
                      onClick={() =>
                        remove.ask({ folder: "registry", names: [b.name], bytes: b.sizeBytes, single: b.name })
                      }
                    />
                  )}
                </div>
              }
            />
          );
        })}
      </SettingsGroup>
    );
  } else if (backups) {
    content = (
      <SettingsGroup>
        <SettingsRow muted title={t("backups.empty.title")} />
      </SettingsGroup>
    );
  } else if (backupsQuery.isError) {
    content = (
      <SettingsGroup>
        <ErrorState error={backupsQuery.error} onRetry={() => void backupsQuery.refetch()} />
      </SettingsGroup>
    );
  }

  return (
    <Section
      grouped={false}
      title={t("backups.registry.title")}
      description={t("backups.registry.description")}
      actions={
        backups && backups.length > 0 ? (
          <div className="flex flex-wrap gap-2">
            <OpenFolderButton folder="registry" />
            {deletable.length > 0 ? (
              <DeleteAllButton
                disabled={restore.isPending || remove.busy}
                onClick={() => remove.ask(allOf("registry", deletable))}
              />
            ) : null}
          </div>
        ) : undefined
      }
    >
      {content}
      {remove.dialog}

      <ConfirmDialog
        open={confirmName !== null}
        onOpenChange={(o) => !o && setConfirmName(null)}
        className="data-[size=default]:sm:max-w-lg"
        title={t("backups.confirm.title")}
        description={
          <Trans
            t={t}
            i18nKey="backups.confirm.description"
            values={{ name: confirmName ?? "" }}
            components={{ file: <span className="font-mono break-words text-foreground" /> }}
          />
        }
        confirmLabel={t("backups.restore")}
        onConfirm={() => confirmName && restore.mutate(confirmName)}
      />
    </Section>
  );
}

/**
 * Cópias dos arquivos do CS2 feitas pelo benchmark. Só lista e abre a pasta: arquivo de jogo nunca é
 * restaurado por aqui (o vídeo volta pelo "Reverter vídeo do CS2" da tela do CS2). Sem backups, não aparece.
 */
function GameBackups() {
  const { t } = useTranslation("restore");
  const gameBackupsQuery = useQuery(queries.gameBackups);
  const backups = gameBackupsQuery.data;
  const remove = useDeleteBackups();
  const deletable = backups?.filter((b) => !b.locked && !b.usedByRevert) ?? [];

  let content: ReactNode;
  if (backups && backups.length > 0) {
    content = (
      <SettingsGroup className="max-h-96 overflow-y-auto">
        {backups.map((b) => (
          <SettingsRow
            key={b.name}
            title={t(`backups.game.kind.${b.kind}`)}
            description={
              <>
                {formatUnixDateTime(b.createdAt)} · {formatBytes(b.sizeBytes)} ·{" "}
                <span className="font-mono text-[13px] break-all">{b.name}</span>
              </>
            }
            meta={
              b.usedByRevert ? (
                <span className="font-medium text-primary">{t("backups.game.usedByRevert")}</span>
              ) : b.locked === "pending" ? (
                t("backups.game.pending")
              ) : undefined
            }
            control={
              b.locked || b.usedByRevert ? undefined : (
                <DeleteBackupButton
                  name={b.name}
                  disabled={remove.busy}
                  onClick={() =>
                    remove.ask({ folder: "cs2bench", names: [b.name], bytes: b.sizeBytes, single: b.name })
                  }
                />
              )
            }
          />
        ))}
      </SettingsGroup>
    );
  } else if (gameBackupsQuery.isError) {
    content = (
      <SettingsGroup>
        <ErrorState error={gameBackupsQuery.error} onRetry={() => void gameBackupsQuery.refetch()} />
      </SettingsGroup>
    );
  } else {
    // Carregando ou sem nenhum backup: quem nunca rodou o benchmark não vê a seção.
    return null;
  }

  return (
    <Section
      grouped={false}
      title={t("backups.game.title")}
      description={t("backups.game.description")}
      actions={
        <div className="flex flex-wrap gap-2">
          <OpenFolderButton folder="cs2bench" />
          {deletable.length > 0 ? (
            <DeleteAllButton disabled={remove.busy} onClick={() => remove.ask(allOf("cs2bench", deletable))} />
          ) : null}
        </div>
      }
    >
      {backups?.some((b) => b.locked === "unknown") ? (
        <StatusMessage tone="warning" className="mb-2">
          {t("backups.game.unknown")}
        </StatusMessage>
      ) : null}
      {content}
      {remove.dialog}
    </Section>
  );
}
