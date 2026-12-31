import { createElement, type ReactNode } from "react";
import { toast as sonner, type Action } from "sonner";
import { Spinner } from "@/components/ui/spinner";

type ToastId = string | number;
type Kind = "plain" | "success" | "info" | "warning" | "error" | "loading";
interface NoticeOptions {
  id?: ToastId;
  description?: ReactNode;
  action?: Action;
  persistent?: boolean;
}

const CONFIRMATION_MS = 10_000;
const active = new Map<ToastId, { nativeId: ToastId; kind: Kind; message: string; options: NoticeOptions }>();

function show(kind: Kind, message: string, options: NoticeOptions = {}): ToastId {
  const { id, description, action } = options;
  const persistent = Boolean(
    options.persistent || action || kind === "error" || kind === "warning" || kind === "loading",
  );
  if (id === undefined && !action && kind !== "loading") {
    for (const [key, notice] of active) {
      if (
        notice.kind === kind &&
        notice.message === message &&
        notice.options.description === description &&
        notice.options.persistent === persistent &&
        !notice.options.action
      )
        return key;
    }
  }

  // Sonner omits its close button for native loading toasts. Render the spinner on a
  // persistent message so it can be closed while the operation is still running.
  const send = kind === "loading" || kind === "plain" ? sonner : sonner[kind];
  const forget = () => {
    if (active.get(key)?.nativeId === nativeId) active.delete(key);
  };
  const nativeId = send(message, {
    id: id === undefined ? undefined : active.get(id)?.nativeId,
    description,
    action: action && {
      ...action,
      onClick: (event) => {
        event.preventDefault();
        action.onClick(event);
      },
    },
    icon: kind === "loading" ? createElement(Spinner, { "aria-hidden": true }) : undefined,
    // Sonner merges updates by id, so always replace the loading duration and content.
    duration: persistent ? Infinity : CONFIRMATION_MS,
    onDismiss: forget,
    onAutoClose: forget,
  });
  const key = id ?? nativeId;
  active.set(key, { nativeId, kind, message, options: { description, action, persistent } });
  return key;
}

export const toast = Object.assign((message: string, options?: NoticeOptions) => show("plain", message, options), {
  success: (message: string, options?: NoticeOptions) => show("success", message, options),
  info: (message: string, options?: NoticeOptions) => show("info", message, options),
  warning: (message: string, options?: NoticeOptions) => show("warning", message, options),
  error: (message: string, options?: NoticeOptions) => show("error", message, options),
  loading: (message: string, options?: NoticeOptions) => show("loading", message, options),
  dismiss(id?: ToastId) {
    if (id === undefined) {
      active.clear();
      sonner.dismiss();
    } else {
      const notice = active.get(id);
      if (!notice) return;
      active.delete(id);
      sonner.dismiss(notice.nativeId);
    }
  },
});
