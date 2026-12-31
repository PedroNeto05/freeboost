import { screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n, { LANGUAGES, type Language } from "@/lib/i18n";
import { useSettings } from "@/stores/settings";
import { renderWithProviders } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { LanguageMenu } from "./language-menu";

// Language names are written in their own language and never translated: safe to query by them.
const option = (code: Language) => LANGUAGES.find((l) => l.code === code)!;
const startsWith = (text: string) => (name: string) => name.startsWith(text);
const trigger = () => screen.getByRole("button", { name: startsWith(i18n.t("layout:sidebar.language")) });

describe("LanguageMenu", () => {
  it("switches the whole interface and tells the backend (set_locale)", async () => {
    const tauri = mockTauri();
    const { user } = renderWithProviders(<LanguageMenu />, { language: "en", sidebar: true });
    const englishLabel = i18n.t("layout:sidebar.language");
    expect(trigger()).toHaveTextContent(option("en").short);

    await user.click(trigger());
    await user.click(await screen.findByRole("menuitemradio", { name: startsWith(option("pt-BR").nativeName) }));

    await waitFor(() => expect(tauri.callsTo("set_locale")).toEqual([{ locale: "pt-BR" }]));
    expect(useSettings.getState().language).toBe("pt-BR");
    expect(document.documentElement.lang).toBe("pt-BR");
    // The label itself is now the Portuguese text.
    expect(i18n.t("layout:sidebar.language")).not.toBe(englishLabel);
    expect(trigger()).toHaveTextContent(i18n.t("layout:sidebar.language"));
    expect(trigger()).toHaveTextContent(option("pt-BR").short);
  });

  it("marks the current language and does nothing when it is picked again", async () => {
    const tauri = mockTauri();
    const { user } = renderWithProviders(<LanguageMenu />, { language: "pt-BR", sidebar: true });

    await user.click(trigger());
    const current = await screen.findByRole("menuitemradio", { name: startsWith(option("pt-BR").nativeName) });
    expect(current).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("menuitemradio", { name: startsWith(option("en").nativeName) })).toHaveAttribute(
      "aria-checked",
      "false",
    );

    await user.click(current);
    expect(tauri.callsTo("set_locale")).toEqual([]);
    expect(useSettings.getState().language).toBe("pt-BR");
  });
});
