import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { DeepScanGroupCard } from "@/components/deepscan/deepscan-group-card";
import { ProfileCard } from "@/components/profiles/profile-card";
import { ConflictHint } from "@/components/tweak-row";
import i18n from "@/lib/i18n";
import SettingsPage from "@/pages/SettingsPage";
import { cs2benchStatus } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { AdminBanner } from "./admin-banner";

/** O jsdom não mede layout: o teste garante que nem o texto nem quem o contém tem classe que corta. */
function clippingClasses(element: HTMLElement) {
  const found: string[] = [];
  for (let node: HTMLElement | null = element; node && node !== document.body; node = node.parentElement) {
    found.push(...[...node.classList].filter((name) => /^(truncate|text-ellipsis|line-clamp-\d+)$/.test(name)));
  }
  return found;
}

describe.each(TEST_LANGUAGES)("textos importantes nunca são cortados (%s)", (language) => {
  it("Configurações: anti-cheat e ajustes perigosos", () => {
    const queryData = { appVersion: "0.1.0", update: null, cs2bench: cs2benchStatus() };
    renderWithProviders(<SettingsPage />, { language, queryData });

    for (const key of ["settings:about.anticheatDescription", "settings:safety.showDangerous.description"] as const) {
      expect(clippingClasses(screen.getByText(i18n.t(key)))).toEqual([]);
    }
  });

  it("aviso de administrador", () => {
    renderWithProviders(<AdminBanner />, { language, queryData: { isAdmin: false } });
    expect(clippingClasses(screen.getByText(i18n.t("layout:admin.title")))).toEqual([]);
  });

  it("aviso de conflito de um ajuste", () => {
    renderWithProviders(
      <ConflictHint conflicts={[{ program: "Xbox", message: "x", severity: "warning", trigger: "enable" }]} />,
      { language },
    );
    expect(clippingClasses(screen.getByText(i18n.t("optimizations:conflicts.mayAffect", { names: "Xbox" })))).toEqual(
      [],
    );
  });

  it("descrição de um grupo do Deep Scan", () => {
    renderWithProviders(
      <DeepScanGroupCard
        group={{
          id: "orphan_folders",
          kind: "folders",
          safe: false,
          defaultSelected: false,
          totalBytes: 1,
          itemCount: 1,
          truncated: false,
          items: [],
        }}
        checked={false}
        checkedItems={new Set()}
        disabled={false}
        onToggleGroup={() => {}}
        onToggleItem={() => {}}
      />,
      { language },
    );
    expect(clippingClasses(screen.getByText(i18n.t("deepscan:groups.orphan_folders.description")))).toEqual([]);
  });

  it("descrição de um perfil", () => {
    const description = "Inclui o perfil Equilibrado, dá prioridade a jogos, ajusta a rede e ativa HAGS.";
    renderWithProviders(
      <ProfileCard
        profile={{
          id: "performance",
          name: "Performance",
          description,
          category: "general",
          icon: "gauge",
          enable: [],
          actions: [],
        }}
        selected={false}
        onSelect={() => {}}
      />,
      { language },
    );
    expect(clippingClasses(screen.getByText(description))).toEqual([]);
  });
});
