import { Globe } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SidebarMenuButton, SidebarMenuItem, useSidebar } from "@/components/ui/sidebar";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { LANGUAGES, type Language } from "@/lib/i18n";
import { setLanguage, useLanguage } from "@/lib/language";

/** Seletor rápido de idioma no rodapé da barra lateral (o completo fica em Configurações). */
export function LanguageMenu({ className }: { className?: string }) {
  const { t } = useTranslation("layout");
  const { state, isMobile } = useSidebar();
  const language = useLanguage();
  const current = LANGUAGES.find((l) => l.code === language) ?? LANGUAGES[0];
  return (
    <SidebarMenuItem>
      <DropdownMenu>
        {/* Tooltip por fora do trigger (e não a prop `tooltip` do SidebarMenuButton): o Slot do
            DropdownMenuTrigger precisa chegar no <button>, não no Tooltip. Só aparece com o menu recolhido. */}
        <Tooltip>
          <TooltipTrigger asChild>
            <DropdownMenuTrigger asChild>
              <SidebarMenuButton className={className}>
                <Globe />
                <span>{t("sidebar.language")}</span>
                <span className="ml-auto text-xs text-muted-foreground tabular-nums">{current.short}</span>
              </SidebarMenuButton>
            </DropdownMenuTrigger>
          </TooltipTrigger>
          {/* No menu estreito nem monta: um balão escondido ainda engoliria o primeiro Esc. */}
          {isMobile ? null : (
            <TooltipContent side="right" hidden={state !== "collapsed"}>
              {t("sidebar.language")}: {current.nativeName}
            </TooltipContent>
          )}
        </Tooltip>
        <DropdownMenuContent side="right" align="end" className="min-w-44">
          <DropdownMenuLabel>{t("sidebar.language")}</DropdownMenuLabel>
          <DropdownMenuSeparator />
          <DropdownMenuRadioGroup value={language} onValueChange={(value) => void setLanguage(value as Language)}>
            {LANGUAGES.map((l) => (
              <DropdownMenuRadioItem key={l.code} value={l.code} lang={l.code}>
                {l.nativeName}
                <span className="ml-auto text-xs text-muted-foreground">{l.short}</span>
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
    </SidebarMenuItem>
  );
}
