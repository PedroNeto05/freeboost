import { create } from "zustand";

export type PageId =
  | "dashboard"
  | "profiles"
  | "optimizations"
  | "cleanup"
  | "deepscan"
  | "games"
  | "cs2"
  | "hardware"
  | "repair"
  | "restore"
  | "apps"
  | "settings";

/** Abas da página do Counter-Strike 2. */
export type Cs2Tab = "video" | "windows" | "latency" | "inGame" | "setup";

type PageTabs = {
  optimizations: "toggle" | "action";
  cleanup: "files" | "memory";
  apps: "programs" | "bloatware" | "startup";
  games: "all" | "valorant";
  cs2: Cs2Tab;
};

type TabLocation = { [P in keyof PageTabs]: { page: P; tab: PageTabs[P] } }[keyof PageTabs];
export type NavigationLocation = { page: PageId; tab?: never } | TabLocation;

export function activeTab(state: NavigationState) {
  const tabs: Partial<Record<PageId, string>> = state.tabs;
  return state.page === "cs2" ? state.cs2Tab : tabs[state.page];
}

export function currentLocation(): NavigationLocation {
  const state = useNavigation.getState();
  // activeTab reads the tab belonging to this page from the same state snapshot.
  return { page: state.page, tab: activeTab(state) } as NavigationLocation;
}

interface NavigationState {
  page: PageId;
  setPage: (page: PageId) => void;
  /** Aqui, e não na página: quem leva até o benchmark também escolhe a aba de vídeo. */
  cs2Tab: Cs2Tab;
  setCs2Tab: (tab: Cs2Tab) => void;
  tabs: Omit<PageTabs, "cs2">;
  setTab: <P extends keyof NavigationState["tabs"]>(page: P, tab: PageTabs[P]) => void;
  goTo: (location: NavigationLocation) => void;
}

export const useNavigation = create<NavigationState>((set) => ({
  page: "dashboard",
  setPage: (page) => set({ page }),
  cs2Tab: "video",
  setCs2Tab: (cs2Tab) => set({ cs2Tab }),
  tabs: { optimizations: "toggle", cleanup: "files", apps: "programs", games: "all" },
  setTab: (page, tab) => set((state) => ({ tabs: { ...state.tabs, [page]: tab } })),
  goTo: ({ page, tab }) =>
    set((state) => {
      if (!tab) return { page };
      if (page === "cs2") return { page, cs2Tab: tab };
      return { page, tabs: { ...state.tabs, [page]: tab } };
    }),
}));
