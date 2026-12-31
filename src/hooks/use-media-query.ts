import { useCallback, useSyncExternalStore } from "react";

/** Se a janela atende à consulta CSS. Já certo no primeiro desenho; só reage a mudanças (sem polling). */
export function useMediaQuery(query: string): boolean {
  const subscribe = useCallback(
    (onChange: () => void) => {
      const media = window.matchMedia(query);
      media.addEventListener("change", onChange);
      return () => media.removeEventListener("change", onChange);
    },
    [query],
  );
  return useSyncExternalStore(subscribe, () => window.matchMedia(query).matches);
}
