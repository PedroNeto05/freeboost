import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactElement,
} from "react";
import { useQuery } from "@tanstack/react-query";
import { LeftoversDialog } from "@/components/apps/leftovers-dialog";
import { UninstallBatchBar } from "@/components/apps/uninstall-batch-bar";
import { Cs2LaunchDock } from "@/components/games/cs2-launch-button";
import { Cs2BenchDialogs } from "@/components/games/cs2-bench-dialogs";
import { RefreshRateDialog } from "@/components/hardware/refresh-rate";
import { AdminBanner } from "@/components/layout/admin-banner";
import { AppSidebar } from "@/components/layout/app-sidebar";
import { TitleBar } from "@/components/layout/title-bar";
import { UpdateDialog } from "@/components/layout/update-dialog";
import { VanguardBanner } from "@/components/layout/vanguard-banner";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { queries } from "@/lib/queries";
import { trackScrollbars } from "@/lib/scrollbars";
import { useNavigation, type PageId } from "@/stores/navigation";
import AppsPage from "@/pages/AppsPage";
import CleanupPage from "@/pages/CleanupPage";
import Cs2Page from "@/pages/Cs2Page";
import DashboardPage from "@/pages/DashboardPage";
import DeepScanPage from "@/pages/DeepScanPage";
import GamesPage from "@/pages/GamesPage";
import HardwarePage from "@/pages/HardwarePage";
import OptimizationsPage from "@/pages/OptimizationsPage";
import ProfilesPage from "@/pages/ProfilesPage";
import RepairPage from "@/pages/RepairPage";
import RestorePage from "@/pages/RestorePage";
import SettingsPage from "@/pages/SettingsPage";

// Elementos estáveis: trocar o contêiner ativo não renderiza de novo a árvore de cada página visitada.
const PAGES: Record<PageId, ReactElement> = {
  dashboard: <DashboardPage />,
  profiles: <ProfilesPage />,
  optimizations: <OptimizationsPage />,
  cleanup: <CleanupPage />,
  deepscan: <DeepScanPage />,
  games: <GamesPage />,
  cs2: <Cs2Page />,
  hardware: <HardwarePage />,
  repair: <RepairPage />,
  restore: <RestorePage />,
  apps: <AppsPage />,
  settings: <SettingsPage />,
};

/**
 * Páginas já visitadas ficam montadas (só escondidas) -> voltar a uma tela é instantâneo
 * e preserva estado e rolagem. Cada página tem seu próprio container de rolagem.
 */
function Pages() {
  const page = useNavigation((s) => s.page);
  const cs2Setup = useNavigation((s) => s.cs2Tab === "setup");
  const cs2Scroller = useRef<HTMLDivElement>(null);
  const cs2ScrollTop = useRef(0);
  const previousCs2Setup = useRef(cs2Setup);
  const [visited, setVisited] = useState<PageId[]>([page]);
  if (!visited.includes(page)) setVisited([...visited, page]);

  // Salva antes que trocar para a aba de altura fixa possa limitar a rolagem da página.
  useLayoutEffect(
    () =>
      useNavigation.subscribe((state, previous) => {
        if (previous.page === "cs2" && state.cs2Tab === "setup" && previous.cs2Tab !== "setup") {
          cs2ScrollTop.current = cs2Scroller.current?.scrollTop ?? 0;
        }
      }),
    [],
  );
  useLayoutEffect(() => {
    if (page === "cs2" && cs2Scroller.current && previousCs2Setup.current !== cs2Setup) {
      previousCs2Setup.current = cs2Setup;
      cs2Scroller.current.scrollTop = cs2Setup ? 0 : cs2ScrollTop.current;
    }
  }, [cs2Setup, page]);

  return (
    <>
      <div className="relative min-h-0 flex-1">
        {visited.map((id) => (
          <div
            key={id}
            ref={id === "cs2" ? cs2Scroller : undefined}
            // Listas virtualizadas (VirtualSettingsList, PAGE_SCROLL_ATTR) rolam com este contêiner.
            data-page-scroll=""
            hidden={id !== page}
            className="absolute inset-0 overflow-y-auto [scrollbar-gutter:stable]"
          >
            {PAGES[id]}
          </div>
        ))}
      </div>
      {/* Fora do que rola: a área de rolagem termina acima do botão, que nunca cobre a interface. */}
      {page === "cs2" ? <Cs2LaunchDock /> : null}
    </>
  );
}

/** Área do botão "Abrir CS2" e folga entre os avisos e o que fica embaixo. */
const CS2_DOCK_HEIGHT = 68;
const NOTICE_GAP = 12;

/** Os avisos sobem para não cobrir o botão do CS2 nem o rodapé (lote de desinstalação). */
function AppToaster({ footerHeight }: { footerHeight: number }) {
  const onCs2 = useNavigation((s) => s.page === "cs2");
  const installed = useQuery(queries.cs2bench).data?.installed;
  const covered = footerHeight + (onCs2 && installed ? CS2_DOCK_HEIGHT : 0);
  const offset = covered > 0 ? { bottom: covered + NOTICE_GAP } : undefined;
  return <Toaster position="bottom-right" offset={offset} mobileOffset={offset} />;
}

export default function App() {
  useEffect(() => trackScrollbars(), []);
  const [footerHeight, setFooterHeight] = useState(0);
  const footer = useCallback((element: HTMLDivElement) => {
    const observer = new ResizeObserver(() => setFooterHeight(element.offsetHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  return (
    <TooltipProvider delayDuration={300}>
      <SidebarProvider className="h-svh overflow-hidden" style={{ "--sidebar-width": "15rem" } as CSSProperties}>
        <AppSidebar />
        <SidebarInset className="min-w-0 overflow-hidden">
          <TitleBar />
          <AdminBanner />
          <VanguardBanner />
          <Pages />
          <div ref={footer} className="flex shrink-0 flex-col">
            {/* Lote de desinstalação: andamento e resumo em qualquer tela. */}
            <UninstallBatchBar />
          </div>
        </SidebarInset>
      </SidebarProvider>
      <UpdateDialog />
      <RefreshRateDialog />
      <AppToaster footerHeight={footerHeight} />
      {/* Restos da desinstalação completa: o desinstalador pode terminar com o usuário em outra tela. */}
      <LeftoversDialog />
      <Cs2BenchDialogs />
    </TooltipProvider>
  );
}
