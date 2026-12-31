// Tests of the render helper itself (what every screen test relies on).
import { useQuery } from "@tanstack/react-query";
import { screen } from "@testing-library/react";
import { useTranslation } from "react-i18next";
import { describe, expect, it } from "vitest";
import { VirtualSettingsList } from "@/components/layout/virtual-settings-list";
import i18n from "@/lib/i18n";
import { queries } from "@/lib/queries";
import { useSettings } from "@/stores/settings";
import { tweak } from "./fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "./render";
import { mockTauri } from "./tauri";

function TweakNames() {
  const { t } = useTranslation("settings");
  const { data = [] } = useQuery(queries.tweaks);
  return (
    <section aria-label={t("title")}>
      {data.map((x) => (
        <p key={x.id}>{x.name}</p>
      ))}
    </section>
  );
}

describe.each(TEST_LANGUAGES)("renderWithProviders (%s)", (language) => {
  it("renders in the requested language with the seeded queries, without calling the backend", () => {
    renderWithProviders(<TweakNames />, { language, queryData: { tweaks: [tweak({ name: "Game Mode" })] } });

    expect(i18n.language).toBe(language);
    expect(useSettings.getState().language).toBe(language);
    expect(screen.getByRole("region", { name: i18n.t("settings:title") })).toBeInTheDocument();
    // Seeded like the boot prefetch: the data is on screen on the first render (no loading state).
    expect(screen.getByText("Game Mode")).toBeInTheDocument();
  });
});

describe("renderWithProviders", () => {
  it("starts every test from a clean app (previous test's language and cache are gone)", async () => {
    expect(i18n.language).toBe("en");
    const tauri = mockTauri({ list_tweaks: [tweak({ name: "Fresh from the backend" })] });
    renderWithProviders(<TweakNames />);

    // Nothing seeded: the query goes to the (mocked) backend instead of reusing the previous test's cache.
    expect(await screen.findByText("Fresh from the backend")).toBeInTheDocument();
    expect(screen.queryByText("Game Mode")).not.toBeInTheDocument();
    expect(tauri.callsTo("list_tweaks")).toHaveLength(1);
  });

  it("gives virtual lists a page viewport with pageScroll (jsdom has no layout)", () => {
    const items = Array.from({ length: 10 }, (_, i) => `row-${i}`);
    const list = (
      <VirtualSettingsList items={items} getKey={(x) => x} renderItem={(x) => x} estimateSize={56} aria-label="rows" />
    );

    const { unmount } = renderWithProviders(list);
    expect(screen.queryAllByRole("listitem")).toHaveLength(0);
    unmount();

    renderWithProviders(list, { pageScroll: true });
    expect(screen.getAllByRole("listitem")).toHaveLength(10);
  });
});
