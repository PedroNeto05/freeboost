import { useState } from "react";

/** Aba atual e as já abertas: uma aba visitada fica montada (só escondida), para voltar sem remontar. */
export function useVisitedTabs<T extends string>(tab: T) {
  const [visited, setVisited] = useState<ReadonlySet<T>>(() => new Set([tab]));
  if (!visited.has(tab)) {
    const next = new Set(visited).add(tab);
    setVisited(next);
    return next;
  }
  return visited;
}
