import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ProfileCard } from "@/components/profiles/profile-card";
import i18n from "@/lib/i18n";
import { actionTweak, profile, tweak } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";

describe.each(TEST_LANGUAGES)("ProfileCard (%s)", (language) => {
  const show = (enable: string[], actions: string[]) =>
    renderWithProviders(
      <ProfileCard
        profile={profile({ enable, actions })}
        tweaks={new Map([tweak({ id: "off", applied: false }), actionTweak({ id: "tool" })].map((t) => [t.id, t]))}
        selected={false}
        onSelect={() => {}}
      />,
      { language },
    );

  it("does not call a profile with only tools complete", () => {
    show([], ["tool"]);
    expect(screen.getByText(i18n.t("profiles:card.tools", { count: 1 }))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("profiles:card.complete"))).not.toBeInTheDocument();
  });

  it("uses the singular when one tweak is missing", () => {
    show(["off"], []);
    expect(screen.getByText(language === "en" ? "1 of 1 remaining" : "Falta 1 de 1")).toBeInTheDocument();
  });
});
