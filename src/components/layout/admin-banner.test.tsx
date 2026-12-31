import { screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { pending } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { AdminBanner } from "./admin-banner";

const relaunchButton = () => screen.getByRole("button", { name: i18n.t("layout:admin.relaunch") });

describe.each(TEST_LANGUAGES)("AdminBanner (%s)", (language) => {
  it("tells the user the app is not elevated and restarts it as administrator", async () => {
    const tauri = mockTauri({ relaunch_as_admin: undefined });
    const { user } = renderWithProviders(<AdminBanner />, { language, queryData: { isAdmin: false } });

    expect(screen.getByRole("status")).toHaveTextContent(i18n.t("layout:admin.title"));
    expect(screen.getByText(i18n.t("layout:admin.detail"), { exact: false })).toBeInTheDocument();
    await user.click(relaunchButton());
    await waitFor(() => expect(tauri.callsTo("relaunch_as_admin")).toHaveLength(1));
  });

  it("shows the backend error when the restart fails and lets the user try again", async () => {
    mockTauri({ relaunch_as_admin: rejectWith("UAC prompt was cancelled (backend message)") });
    const { user } = renderWithProviders(<AdminBanner />, { language, queryData: { isAdmin: false } });

    await user.click(relaunchButton());
    expect(await screen.findByText(i18n.t("layout:admin.relaunchFailed"))).toBeInTheDocument();
    expect(screen.getByText("UAC prompt was cancelled (backend message)")).toBeInTheDocument();
    await waitFor(() => expect(relaunchButton()).toBeEnabled());
  });

  it("disables the button while the restart is in progress", async () => {
    mockTauri({ relaunch_as_admin: pending });
    const { user } = renderWithProviders(<AdminBanner />, { language, queryData: { isAdmin: false } });

    await user.click(relaunchButton());
    await waitFor(() =>
      expect(screen.getByRole("button", { name: (n) => n.includes(i18n.t("layout:admin.relaunch")) })).toBeDisabled(),
    );
  });
});

// Regression: the sentence wrapped and left its last word alone on a second line.
describe.each([
  ["en", "Some tweaks require this permission."],
  ["pt-BR", "Alguns ajustes exigem essa permissão."],
] as const)("AdminBanner sentence (%s)", (language, sentence) => {
  it("is short and only shows where it fits on one line", () => {
    renderWithProviders(<AdminBanner />, { language, queryData: { isAdmin: false } });
    expect(screen.getByText(sentence)).toHaveClass("hidden", "@min-[52rem]/admin:inline");
  });
});

describe("AdminBanner hidden", () => {
  it("is not shown when the app runs as administrator", () => {
    renderWithProviders(<AdminBanner />, { queryData: { isAdmin: true } });
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("is not shown while the check is still running", () => {
    mockTauri({ is_admin: pending });
    renderWithProviders(<AdminBanner />);
    expect(screen.queryByRole("status")).toBeNull();
  });
});
