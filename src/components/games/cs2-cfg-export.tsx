import { useMutation } from "@tanstack/react-query";
import { Download } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import type { LoadedCfg } from "@/components/games/cs2-cfg-import";
import { Cs2CfgNotices } from "@/components/games/cs2-cfg-notices";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { api } from "@/lib/api";
import { type CfgExport, type CfgSetting, type CfgValues, exportCfg, suggestedCfgName } from "@/lib/cs2-cfg";
import { errorMessage } from "@/lib/format";

interface Props {
  settings: readonly CfgSetting[];
  file: LoadedCfg | null;
  /** Current state of the screen. */
  values: CfgValues;
  touched?: ReadonlySet<string>;
}

export function Cs2CfgExport({ settings, file, values, touched }: Props) {
  const { t } = useTranslation("games");
  const [open, setOpen] = useState(false);
  // Só com o diálogo aberto: com um arquivo grande, refazer a cada passo de um controle pesaria.
  const result = open ? exportCfg(file, settings, values, touched) : null;
  const rows = result ? [...result.changed, ...result.added] : [];

  const save = useMutation({
    mutationFn: ({ bytes }: CfgExport) =>
      api.cs2CfgSave(suggestedCfgName(file?.fileName), Array.from(bytes), file ? Array.from(file.bytes) : null),
    onSuccess: (path) => {
      // Cancelled in the Windows dialog: stay where we were.
      if (path === null) return;
      const stem = (path.split(/[\\/]/).pop() ?? path).replace(/\.cfg$/i, "");
      const name = /\s/.test(stem) ? `"${stem}"` : stem;
      toast.success(t("cfgFile.export.saved"), {
        description: t("cfgFile.export.savedHint", { path, name }),
        persistent: true,
      });
      setOpen(false);
    },
    onError: (error) => toast.error(t("cfgFile.export.failed"), { description: errorMessage(error) }),
  });

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button type="button" aria-label={t("cfgFile.export.button")} title={t("cfgFile.export.button")}>
          <Download />
          <span className="@max-[26rem]/preview-column:hidden">{t("cfgFile.export.button")}</span>
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[calc(100vh-2rem)] grid-cols-[minmax(0,1fr)] overflow-y-auto sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{t("cfgFile.export.title")}</DialogTitle>
          <DialogDescription>
            {t(`cfgFile.export.${!file ? "scratch" : rows.length > 0 ? "description" : "unchanged"}`)}
          </DialogDescription>
        </DialogHeader>
        {rows.length > 0 && (
          <div className="rounded-md border">
            <table className="w-full text-left text-xs">
              <thead className="text-muted-foreground">
                <tr>
                  <th className="p-2 font-medium">{t("cfgFile.export.setting")}</th>
                  {file && <th className="p-2 font-medium">{t("cfgFile.export.before")}</th>}
                  <th className="p-2 font-medium">{t(`cfgFile.export.${file ? "after" : "value"}`)}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.name} className="border-t">
                    <th scope="row" className="p-2 font-mono font-normal break-all">
                      {row.name}
                    </th>
                    {file && <td className="p-2 text-muted-foreground">{row.before ?? t("cfgFile.export.missing")}</td>}
                    <td className="p-2 text-primary">{row.after}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <Cs2CfgNotices notices={result?.notices ?? []} />
        <DialogFooter>
          <Button type="button" disabled={save.isPending} onClick={() => result && save.mutate(result)}>
            {t("cfgFile.export.save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
