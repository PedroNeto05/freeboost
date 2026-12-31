/** Uma resposta que nunca chega: mantém a tela no estado "em andamento". */
export const pending = <T = never>() => new Promise<T>(() => {});

/** Uma resposta do backend que o teste solta (ou recusa) quando quiser. */
export function deferred<T = void>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}
