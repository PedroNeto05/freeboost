import type { UnlistenFn } from "@tauri-apps/api/event";

/** Remove um ouvinte do Tauri. O unlisten é assíncrono por baixo, e falhas ao removê-lo não importam. */
export function stopListening(unlisten: UnlistenFn | null | undefined) {
  if (!unlisten) return;
  try {
    void Promise.resolve(unlisten() as unknown).catch(() => {});
  } catch {
    /* ignorado */
  }
}

/**
 * Para efeitos: inscreve e devolve a limpeza. Se o componente desmontar antes de a inscrição terminar,
 * o ouvinte é removido assim que chegar.
 */
export function subscribeWhileMounted(subscribe: () => Promise<UnlistenFn>): () => void {
  let unlisten: UnlistenFn | undefined;
  let disposed = false;
  subscribe()
    .then((fn) => (disposed ? stopListening(fn) : (unlisten = fn)))
    .catch(() => {});
  return () => {
    disposed = true;
    stopListening(unlisten);
  };
}

/** Os comandos do backend rejeitam com `{ kind, message }`; `null` para qualquer outro erro. */
export function asCommandError(error: unknown): { kind: unknown; message: unknown } | null {
  return typeof error === "object" && error !== null && "kind" in error && "message" in error ? error : null;
}
