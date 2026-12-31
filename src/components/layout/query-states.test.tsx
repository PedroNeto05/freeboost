import { screen } from "@testing-library/react";
import { Inbox } from "lucide-react";
import { describe, expect, it, vi } from "vitest";
import i18n from "@/lib/i18n";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { runOutsideTauri } from "@/test/tauri";
import { EmptyState, ErrorState } from "./query-states";

// Shared by several screens (Cleanup, Apps, Restore...): the list states look and read the same everywhere.
describe.each(TEST_LANGUAGES)("query states (%s)", (language) => {
  it("ErrorState shows the default title, the backend message and a retry button", async () => {
    const onRetry = vi.fn<() => void>();
    const { user } = renderWithProviders(<ErrorState error="Access denied (backend message)" onRetry={onRetry} />, {
      language,
    });

    expect(screen.getByText(i18n.t("cleanup:queryStates.loadFailed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it("ErrorState takes a custom title and has no retry button without onRetry", () => {
    renderWithProviders(<ErrorState error={new Error("Disk not found")} title="Couldn't list the programs" />, {
      language,
    });

    expect(screen.getByText("Couldn't list the programs")).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cleanup:queryStates.loadFailed"))).not.toBeInTheDocument();
    expect(screen.getByText("Disk not found")).toBeInTheDocument();
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("ErrorState falls back to a generic message (unknown error, or opened outside the app)", () => {
    const { unmount } = renderWithProviders(<ErrorState error={{ code: 5 }} />, { language });
    expect(screen.getByText(i18n.t("common:errors.unknown"))).toBeInTheDocument();
    unmount();

    runOutsideTauri();
    renderWithProviders(<ErrorState error="ignored" />, { language });
    expect(screen.getByText(i18n.t("common:errors.onlyInApp"))).toBeInTheDocument();
  });

  it("EmptyState shows its title, description and actions", () => {
    renderWithProviders(
      <EmptyState icon={Inbox} title={i18n.t("cleanup:empty.title", { lng: language })} description="Nothing here">
        <button type="button">{i18n.t("common:actions.refresh", { lng: language })}</button>
      </EmptyState>,
      { language },
    );

    expect(screen.getByText(i18n.t("cleanup:empty.title"))).toBeInTheDocument();
    expect(screen.getByText("Nothing here")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: i18n.t("common:actions.refresh") })).toBeInTheDocument();
  });
});
