import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Plus, ShieldAlert } from "lucide-react";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { errorMessage } from "@/lib/format";
import { Note } from "@/components/layout/note";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { OperationProgress } from "@/components/layout/operation-progress";
import { withOperation } from "@/lib/operation-progress";
import { queries } from "@/lib/queries";
import { openProtectionSettings } from "./open-protection-settings";

export function CreateRestorePointDialog() {
  const { t } = useTranslation(["restore", "common"]);
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  // Texto padrão no idioma atual (vira a descrição do ponto no Windows).
  const [description, setDescription] = useState(() => t("create.defaultDescription"));
  /** Proteção do Sistema desligada: o diálogo explica e oferece abrir a configuração do Windows. */
  const [protectionOff, setProtectionOff] = useState<string | null>(null);

  const create = useMutation({
    mutationFn: (desc: string) => withOperation("restoreCreate", () => api.restoreCreatePoint(desc, true)),
    onMutate: () => setProtectionOff(null),
    onSuccess: (result) => {
      if (result.ok) {
        toast.success(t("create.created"), { description: result.message || undefined });
        setOpen(false);
        void queryClient.invalidateQueries({ queryKey: queries.restorePoints.queryKey });
      } else if (result.protectionOff) {
        setProtectionOff(result.message);
      } else {
        toast.error(t("create.failed"), { description: result.message });
      }
    },
    onError: (error) => toast.error(t("create.failed"), { description: errorMessage(error) }),
  });

  const onOpenChange = (next: boolean) => {
    if (create.isPending) return; // não fecha no meio da criação
    if (next) {
      setDescription(t("create.defaultDescription"));
      setProtectionOff(null);
    }
    setOpen(next);
  };

  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    const desc = description.trim() || t("create.defaultDescription");
    create.mutate(desc);
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger asChild>
        <Button variant="outline">
          <Plus />
          {t("create.trigger")}
        </Button>
      </DialogTrigger>
      <DialogContent showCloseButton={!create.isPending}>
        <form onSubmit={onSubmit} className="grid gap-4">
          <DialogHeader>
            <DialogTitle>{t("create.title")}</DialogTitle>
            <DialogDescription>{t("create.description")}</DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            <Label htmlFor="restore-point-description">{t("create.label")}</Label>
            <Input
              id="restore-point-description"
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              maxLength={200}
              disabled={create.isPending}
              autoFocus
            />
          </div>
          {protectionOff ? (
            <Note icon={ShieldAlert} tone="warning">
              {protectionOff} {t("create.tryAgainHint")}
            </Note>
          ) : null}
          <OperationProgress only={["restoreCreate"]} />
          <DialogFooter>
            {protectionOff ? (
              <Button type="button" variant="outline" onClick={openProtectionSettings}>
                {t("protection.open")}
              </Button>
            ) : null}
            <DialogClose asChild>
              <Button type="button" variant="outline" disabled={create.isPending}>
                {t("common:actions.cancel")}
              </Button>
            </DialogClose>
            <Button type="submit" disabled={create.isPending}>
              {create.isPending ? <Spinner aria-label={t("create.creatingLabel")} /> : <Plus />}
              {create.isPending ? t("create.creating") : t("create.submit")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
