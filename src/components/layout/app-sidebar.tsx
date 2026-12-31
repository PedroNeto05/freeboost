import { useQuery } from "@tanstack/react-query";
import { Download, PanelLeftClose, PanelLeftOpen, Zap } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  useSidebar,
} from "@/components/ui/sidebar";
import { queries } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { useNavigation } from "@/stores/navigation";
import { useUpdateBlockReason, useUpdater } from "@/stores/updater";
import { LanguageMenu } from "./language-menu";
import { NAV_GROUPS, SETTINGS_ITEM, type NavItem } from "./nav-items";
import { SidebarOperationProgress } from "./sidebar-operation-progress";

/**
 * Estados visuais bem distintos:
 * - hover: fundo bem leve, texto normal;
 * - ativo (só vem de useNavigation): fundo + texto verde + barrinha à esquerda;
 * - foco por teclado: apenas o anel (focus-visible), sem fundo.
 */
const ITEM_CLASS = cn(
  // Sem transição de cor: o destaque troca no mesmo frame do clique (nada de "rastro" no item anterior).
  "relative h-10 gap-3 px-2.5 font-normal text-sidebar-foreground",
  "hover:bg-sidebar-accent/50 hover:text-sidebar-foreground active:bg-sidebar-accent/70",
  "data-active:bg-sidebar-accent data-active:font-medium data-active:text-sidebar-primary data-active:hover:bg-sidebar-accent data-active:hover:text-sidebar-primary",
  "before:absolute before:inset-y-2.5 before:left-0 before:w-[3px] before:rounded-full before:bg-sidebar-primary before:opacity-0 data-active:before:opacity-100 group-data-[collapsible=icon]:before:hidden",
);

function NavMenuItem({ item }: { item: NavItem }) {
  const { t } = useTranslation("layout");
  const active = useNavigation((s) => s.page === item.id);
  const setPage = useNavigation((s) => s.setPage);
  const { setOpenMobile } = useSidebar();
  const Icon = item.icon;
  const label = t(`nav.${item.id}`);
  return (
    <SidebarMenuItem>
      <SidebarMenuButton
        isActive={active}
        tooltip={label}
        aria-current={active ? "page" : undefined}
        onClick={() => {
          setPage(item.id);
          // Janela estreita: o menu está por cima do conteúdo e sai da frente depois da escolha.
          setOpenMobile(false);
        }}
        className={ITEM_CLASS}
      >
        <Icon />
        <span>{label}</span>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}

function CollapseButton() {
  const { t } = useTranslation("layout");
  const { open, isMobile, toggleSidebar } = useSidebar();
  // No menu estreito o botão fecha o menu; a preferência recolhido/expandido da janela larga não muda.
  const Icon = isMobile || open ? PanelLeftClose : PanelLeftOpen;
  const label = isMobile ? t("sidebar.closeMenu") : open ? t("sidebar.collapse") : t("sidebar.expand");
  return (
    <SidebarMenuItem>
      <SidebarMenuButton tooltip={label} onClick={toggleSidebar} className={cn(ITEM_CLASS, "text-muted-foreground")}>
        <Icon />
        <span>{label}</span>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}

/** Aparece só quando a checagem da abertura achou uma Release nova; fica até o usuário atualizar. */
function UpdateMenuItem() {
  const { t } = useTranslation("layout");
  const { data: update } = useQuery(queries.update);
  const setDialogOpen = useUpdater((s) => s.setDialogOpen);
  const blocked = useUpdateBlockReason();
  const { setOpenMobile } = useSidebar();
  if (!update) return null;
  // aria-disabled (e não disabled): o botão continua recebendo o ponteiro para mostrar o motivo no tooltip.
  return (
    <SidebarMenuItem>
      <SidebarMenuButton
        aria-disabled={blocked ? true : undefined}
        tooltip={
          blocked
            ? { children: t(`update.${blocked}`), hidden: false }
            : t("update.menuTooltip", { version: update.version })
        }
        onClick={() => {
          if (blocked) return;
          setOpenMobile(false);
          setDialogOpen(true);
        }}
        className={cn(
          ITEM_CLASS,
          "font-medium text-primary hover:text-primary",
          "aria-disabled:pointer-events-auto aria-disabled:cursor-not-allowed",
        )}
      >
        <Download />
        <span>{t("update.menuItem")}</span>
        <span className="ml-auto text-xs font-normal text-muted-foreground tabular-nums">v{update.version}</span>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}

export function AppSidebar() {
  const { t } = useTranslation("layout");
  const { data: version } = useQuery(queries.appVersion);
  return (
    <Sidebar collapsible="icon">
      <SidebarHeader
        data-tauri-drag-region
        className="h-12 shrink-0 justify-center px-4 group-data-[collapsible=icon]:px-2"
      >
        <div className="pointer-events-none flex items-center gap-2.5 select-none group-data-[collapsible=icon]:justify-center">
          <div className="flex size-6 shrink-0 items-center justify-center rounded-md bg-primary text-primary-foreground">
            <Zap className="size-3.5 fill-current" />
          </div>
          <span className="truncate text-sm font-semibold group-data-[collapsible=icon]:hidden">FreeBoost</span>
          {version ? (
            <span className="text-xs text-muted-foreground tabular-nums group-data-[collapsible=icon]:hidden">
              v{version}
            </span>
          ) : null}
        </div>
      </SidebarHeader>
      <SidebarContent className="gap-0 pt-1 group-data-[collapsible=icon]:overflow-auto">
        {NAV_GROUPS.map((group) => (
          <SidebarGroup key={group.id} className="py-1.5">
            <SidebarGroupLabel className="h-7 px-2.5 font-normal text-muted-foreground">
              {t(`nav.groups.${group.id}`)}
            </SidebarGroupLabel>
            <SidebarGroupContent>
              <SidebarMenu className="gap-0.5">
                {group.items.map((item) => (
                  <NavMenuItem key={item.id} item={item} />
                ))}
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
        ))}
      </SidebarContent>
      <SidebarOperationProgress />
      <SidebarFooter className="shrink-0 border-t border-sidebar-border">
        <SidebarMenu className="gap-0.5">
          <UpdateMenuItem />
          <NavMenuItem item={SETTINGS_ITEM} />
          <LanguageMenu className={cn(ITEM_CLASS, "text-muted-foreground")} />
          <CollapseButton />
        </SidebarMenu>
      </SidebarFooter>
    </Sidebar>
  );
}
