import { isTauri } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";
import { api } from "@/lib/api";
import { useSettings, type Theme } from "@/stores/settings";

const SYSTEM_LIGHT = "(prefers-color-scheme: light)";
const THEME_CHANGE = "freeboost-theme-change";

function subscribeToColorScheme(onChange: () => void) {
  document.addEventListener(THEME_CHANGE, onChange);
  return () => document.removeEventListener(THEME_CHANGE, onChange);
}

function getColorScheme() {
  return document.documentElement.dataset.theme === "light" ? "light" : "dark";
}

export function useColorScheme() {
  return useSyncExternalStore(subscribeToColorScheme, getColorScheme);
}

/** O script no head aplica o primeiro tema. Aqui a preferência do store passa a acompanhar o sistema. */
export function startTheme() {
  const root = document.documentElement;
  let media: MediaQueryList | undefined;
  let nativeUpdate = Promise.resolve();
  let initial = true;
  let transitionFrame = 0;

  const apply = (theme: Exclude<Theme, "system">) => {
    if (!initial && root.dataset.theme === theme) return;
    if (!initial) {
      // Evita animar entre as paletas enquanto os fundos da página já trocaram de cor.
      root.dataset.themeChanging = "";
      cancelAnimationFrame(transitionFrame);
      transitionFrame = requestAnimationFrame(() => {
        transitionFrame = requestAnimationFrame(() => delete root.dataset.themeChanging);
      });
    }
    root.dataset.theme = theme;
    root.classList.toggle("dark", theme !== "light");
    document.dispatchEvent(new Event(THEME_CHANGE));

    if (isTauri()) {
      const color = getComputedStyle(root).getPropertyValue("--window-background").trim() || "#121212";
      const reveal = initial;
      nativeUpdate = nativeUpdate
        .then(() => api.syncWindowBackground(color, reveal))
        .catch((error) => console.warn("Falha ao atualizar o fundo da janela:", error));
    }
    initial = false;
  };
  const onSystemChange = (event: MediaQueryListEvent) => apply(event.matches ? "light" : "dark");

  const select = (theme: Theme) => {
    media?.removeEventListener("change", onSystemChange);
    media = undefined;
    if (theme === "system") {
      media = window.matchMedia(SYSTEM_LIGHT);
      media.addEventListener("change", onSystemChange);
      apply(media.matches ? "light" : "dark");
    } else {
      apply(theme);
    }
  };

  select(useSettings.getState().theme);
  const unsubscribe = useSettings.subscribe((state, previous) => {
    if (state.theme !== previous.theme) select(state.theme);
  });
  return () => {
    unsubscribe();
    media?.removeEventListener("change", onSystemChange);
    cancelAnimationFrame(transitionFrame);
    delete root.dataset.themeChanging;
  };
}
