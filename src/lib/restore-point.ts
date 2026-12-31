import { api } from "@/lib/api";
import { invalidate } from "@/lib/queries";

/** A Proteção do Sistema está desligada: a UI oferece seguir sem ponto ou abrir a configuração. */
export class ProtectionOffError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ProtectionOffError";
  }
}

/**
 * Cria um ponto de restauração antes de mudar o sistema. Lança `ProtectionOffError` se a Proteção do
 * Sistema estiver desligada (o FreeBoost nunca a liga sozinho) e `Error` em qualquer outra falha.
 */
export async function createRestorePoint(description: string, alreadyTracked = false) {
  const result = await api.restoreCreatePoint(description, alreadyTracked);
  if (result.protectionOff) throw new ProtectionOffError(result.message);
  if (!result.ok) throw new Error(result.message);
  void invalidate("restorePoints");
  return result;
}
