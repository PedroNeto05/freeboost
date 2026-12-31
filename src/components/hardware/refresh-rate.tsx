import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import { create } from "zustand";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { errorMessage, formatNumber } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import type { RefreshAction, RefreshPreview } from "@/lib/types";

const usePreview = create<{ busy: boolean; preview: RefreshPreview | null }>(() => ({ busy: false, preview: null }));

function showError(error: unknown) {
  toast.error(i18n.t("hardware:refresh.failed"), { description: errorMessage(error) });
}

async function previewRate(token: string) {
  if (usePreview.getState().busy) return;
  usePreview.setState({ busy: true });
  try {
    const preview = await api.refreshPreviewStart(token);
    usePreview.setState({ preview });
    await api.refreshPreviewWait(preview.id);
  } catch (error) {
    showError(error);
  } finally {
    usePreview.setState({ preview: null });
    await invalidate("hardware");
    usePreview.setState({ busy: false });
  }
}

export function RefreshRateButtons({ actions }: { actions?: RefreshAction[] }) {
  const { t } = useTranslation("hardware");
  const busy = usePreview((state) => state.busy);
  if (!actions?.length) return null;

  return (
    <div className="flex flex-wrap gap-2">
      {actions.map(({ token, rate, restore }) => (
        <Button key={token} variant="outline" disabled={busy} onClick={() => void previewRate(token)}>
          {t(restore ? "refresh.restore" : "refresh.use", { rate: formatNumber(rate) })}
        </Button>
      ))}
    </div>
  );
}

function ConfirmRate({ preview }: { preview: RefreshPreview }) {
  const { t } = useTranslation("hardware");
  const secondsLeft = () => Math.max(0, Math.ceil((preview.deadlineMs - Date.now()) / 1000));
  const [seconds, setSeconds] = useState(secondsLeft);
  const [deciding, setDeciding] = useState(false);

  useEffect(() => {
    const timer = window.setInterval(
      () => setSeconds(Math.max(0, Math.ceil((preview.deadlineMs - Date.now()) / 1000))),
      200,
    );
    return () => window.clearInterval(timer);
  }, [preview.deadlineMs]);

  async function decide(keep: boolean) {
    if (deciding) return;
    setDeciding(true);
    try {
      await api.refreshPreviewDecide(preview.id, keep);
    } catch (error) {
      showError(error);
      setDeciding(false);
    }
  }

  return (
    <AlertDialog open onOpenChange={(open) => !open && void decide(false)}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{t("refresh.confirm")}</AlertDialogTitle>
          <AlertDialogDescription>{t("refresh.countdown", { seconds: formatNumber(seconds) })}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel disabled={deciding}>{t("refresh.undo")}</AlertDialogCancel>
          <Button disabled={deciding || seconds === 0} onClick={() => void decide(true)}>
            {t("refresh.keep")}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

export function RefreshRateDialog() {
  const preview = usePreview((state) => state.preview);
  return preview ? <ConfirmRate key={preview.id} preview={preview} /> : null;
}
