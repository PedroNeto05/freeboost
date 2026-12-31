import { screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import type { ActionResult, AppxApp } from "@/lib/types";
import { actionResult, appxApp, daysAgo, tweak } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { BloatwareFooter, BloatwareTab, type BloatSelection, useBloatware } from "./bloatware-tab";

/** The tab and its footer, wired like AppsPage does (the page keeps the selection). */
function Bloatware() {
  const [selection, setSelection] = useState<BloatSelection>(null);
  const state = useBloatware(selection, setSelection);
  return (
    <>
      <BloatwareTab state={state} />
      <footer>
        <BloatwareFooter state={state} />
      </footer>
    </>
  );
}

// Names come from the backend: product names (Microsoft Teams, Solitaire) are never translated.
const news = appxApp({ id: "Microsoft.BingNews", name: "News" });
const weather = appxApp({ id: "Microsoft.BingWeather", name: "Weather", lastUsed: daysAgo(200) });
const solitaire = appxApp({ id: "Microsoft.MicrosoftSolitaireCollection", name: "Microsoft Solitaire Collection" });
const mediaPlayer = appxApp({
  id: "Microsoft.ZuneMusic",
  name: "Media Player",
  recommendedRemove: false,
  lastUsed: daysAgo(0),
});
const teams = appxApp({ id: "MSTeams", name: "Microsoft Teams", publisher: "", recommendedRemove: false });

const APPS = [teams, weather, mediaPlayer, news, solitaire];
const RECOMMENDED_IDS = [solitaire.id, news.id, weather.id];

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
/** Each row is a <label> around the checkbox: its accessible name starts with the app name. */
const checkbox = (name: string) => screen.getByRole("checkbox", { name: new RegExp(`^${escape(name)}`) });
const rows = () =>
  within(screen.getByRole("list", { name: i18n.t("apps:bloatware.listLabel") })).getAllByRole("listitem");
const rowOf = (name: string) => {
  const row = rows().find((r) => r.textContent?.startsWith(name));
  if (!row) throw new Error(`No row for ${name}`);
  return row;
};
const footer = () => screen.getByRole("contentinfo");
const removeButton = () => within(footer()).getByRole("button");

/** Paragraph rendered by <Trans> from a translation with tags (`<num>3</num> of 5 apps selected`). */
const textOf = (translation: string) => {
  const text = translation.replace(/<\/?\w+>/g, "");
  return screen.getByText((_, el) => el?.tagName === "P" && el.textContent === text);
};

describe.each(TEST_LANGUAGES)("BloatwareTab (%s)", (language) => {
  const render = (apps: AppxApp[] = APPS) =>
    renderWithProviders(<Bloatware />, { language, queryData: { apps, tweaks: [tweak()] }, pageScroll: true });

  async function confirmRemoval(user: ReturnType<typeof render>["user"]) {
    await user.click(removeButton());
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("apps:bloatware.confirm.remove") }));
  }

  it("lists the suggested apps first, already selected, with product names as the backend sends them", () => {
    render();

    expect(rows().map((r) => APPS.find((a) => r.textContent?.startsWith(a.name))?.name)).toEqual([
      "Microsoft Solitaire Collection",
      "News",
      "Weather",
      "Media Player",
      "Microsoft Teams",
    ]);
    for (const name of ["Microsoft Solitaire Collection", "News", "Weather"]) {
      expect(checkbox(name)).toBeChecked();
      expect(within(rowOf(name)).getByText(i18n.t("apps:bloatware.suggested"))).toBeInTheDocument();
    }
    for (const name of ["Media Player", "Microsoft Teams"]) {
      expect(checkbox(name)).not.toBeChecked();
      expect(within(rowOf(name)).queryByText(i18n.t("apps:bloatware.suggested"))).not.toBeInTheDocument();
    }
    expect(textOf(i18n.t("apps:bloatware.selected", { count: 5, selected: "3" }))).toBeInTheDocument();
    expect(removeButton()).toHaveTextContent(i18n.t("apps:bloatware.removeCount", { count: 3 }));
  });

  it("shows the publisher and the last use", () => {
    render();

    expect(rowOf("Weather")).toHaveTextContent(
      `Microsoft Corporation · ${i18n.t("apps:usage.notUsedFor", { count: 200, days: "200" })}`,
    );
    expect(rowOf("Media Player")).toHaveTextContent(i18n.t("apps:usage.today"));
    // No record: only the publisher. Unknown publisher: fallback text.
    expect(within(rowOf("News")).getByText("Microsoft Corporation")).toBeInTheDocument();
    expect(within(rowOf("Microsoft Teams")).getByText(i18n.t("apps:unknownPublisher"))).toBeInTheDocument();
  });

  it("selects and deselects an app by its checkbox or anywhere on its row", async () => {
    const { user } = render();

    await user.click(checkbox("News"));
    expect(checkbox("News")).not.toBeChecked();
    await user.click(within(rowOf("Media Player")).getByText("Media Player"));
    expect(checkbox("Media Player")).toBeChecked();

    expect(textOf(i18n.t("apps:bloatware.selected", { count: 5, selected: "3" }))).toBeInTheDocument();
    expect(removeButton()).toHaveTextContent(i18n.t("apps:bloatware.removeCount", { count: 3 }));
  });

  it("deselects everything and selects the recommended again, keeping manual picks", async () => {
    const { user } = render();

    await user.click(screen.getByRole("button", { name: i18n.t("apps:bloatware.clearAll") }));
    expect(screen.getAllByRole("checkbox").filter((c) => c.getAttribute("aria-checked") === "true")).toEqual([]);
    expect(removeButton()).toBeDisabled();
    expect(screen.getByRole("button", { name: i18n.t("apps:bloatware.clearAll") })).toBeDisabled();

    await user.click(checkbox("Media Player"));
    await user.click(screen.getByRole("button", { name: i18n.t("apps:bloatware.selectRecommended") }));
    for (const name of ["Microsoft Solitaire Collection", "News", "Weather", "Media Player"]) {
      expect(checkbox(name)).toBeChecked();
    }
    expect(checkbox("Microsoft Teams")).not.toBeChecked();
  });

  // Regression: with nothing selected the button read "Remover 0 app" in pt-BR (pt-BR treats 0 as singular,
  // and `removeCount` had no `_zero` form).
  it("never uses the singular on the Remove button when nothing is selected", async () => {
    const { user } = render();

    await user.click(screen.getByRole("button", { name: i18n.t("apps:bloatware.clearAll") }));

    expect(removeButton()).toHaveTextContent(i18n.t("apps:bloatware.removeCount", { count: 0 }));
    expect(removeButton().textContent).not.toBe(i18n.t("apps:bloatware.removeCount_one", { count: 0 }));
  });

  it("removes the selected apps only after confirming", async () => {
    const tauri = mockTauri({
      apps_remove: actionResult({ message: "3 apps removed." }),
      apps_list: [mediaPlayer, teams],
    });
    const { user } = render();

    // Cancel: nothing is removed.
    await user.click(removeButton());
    const dialog = await screen.findByRole("alertdialog", {
      name: i18n.t("apps:bloatware.confirm.title", { count: 3 }),
    });
    expect(within(dialog).getByText(i18n.t("apps:bloatware.confirm.description"))).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("apps_remove")).toEqual([]);

    // Confirm: removes exactly the selected ones, then reads the list again.
    await confirmRemoval(user);
    await waitFor(() => expect(tauri.callsTo("apps_remove")).toEqual([{ ids: RECOMMENDED_IDS }]));
    expect(await screen.findByText(i18n.t("apps:bloatware.toast.removed"))).toBeInTheDocument();
    expect(screen.getByText("3 apps removed.")).toBeInTheDocument();
    await waitFor(() => expect(rows()).toHaveLength(2));
    expect(tauri.callsTo("apps_list")).toHaveLength(1);
    // Store apps feed the Optimizations detections (e.g. Copilot "Already done").
    expect(queryClient.getQueryState(queries.tweaks.queryKey)?.isInvalidated).toBe(true);
    // Selection back to "recommended" (none left): nothing selected.
    expect(removeButton()).toBeDisabled();
  });

  it("removes a hand-picked selection", async () => {
    const tauri = mockTauri({ apps_remove: actionResult(), apps_list: APPS });
    const { user } = render();

    await user.click(screen.getByRole("button", { name: i18n.t("apps:bloatware.clearAll") }));
    await user.click(checkbox("Microsoft Teams"));
    await confirmRemoval(user);

    await waitFor(() => expect(tauri.callsTo("apps_remove")).toEqual([{ ids: [teams.id] }]));
  });

  it("tells when some apps were not removed", async () => {
    mockTauri({
      apps_remove: actionResult({ ok: false, message: "Weather could not be removed." }),
      apps_list: [weather],
    });
    const { user } = render();

    await confirmRemoval(user);

    expect(await screen.findByText(i18n.t("apps:bloatware.toast.partial"))).toBeInTheDocument();
    expect(screen.getByText("Weather could not be removed.")).toBeInTheDocument();
  });

  it("shows the backend error and reads the list again when removing fails", async () => {
    const tauri = mockTauri({ apps_remove: rejectWith("Access denied"), apps_list: APPS });
    const { user } = render();

    await confirmRemoval(user);

    expect(await screen.findByText(i18n.t("apps:bloatware.toast.failed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied")).toBeInTheDocument();
    await waitFor(() => expect(tauri.callsTo("apps_list")).toHaveLength(1));
    // The selection is kept so the user can try again.
    await waitFor(() => expect(removeButton()).toBeEnabled());
    expect(checkbox("News")).toBeChecked();
  });

  it("locks the selection while removing", async () => {
    let finish!: (result: ActionResult) => void;
    mockTauri({ apps_remove: () => new Promise((resolve) => (finish = resolve)), apps_list: APPS });
    const { user } = render();

    await confirmRemoval(user);

    await waitFor(() => expect(removeButton()).toHaveTextContent(i18n.t("apps:bloatware.removing")));
    expect(removeButton()).toBeDisabled();
    expect(within(footer()).getByRole("status", { name: i18n.t("apps:bloatware.removing") })).toBeInTheDocument();
    expect(checkbox("News")).toBeDisabled();
    expect(screen.getByRole("button", { name: i18n.t("apps:bloatware.selectRecommended") })).toBeDisabled();
    expect(screen.getByRole("button", { name: i18n.t("apps:bloatware.clearAll") })).toBeDisabled();

    finish(actionResult());
    await waitFor(() => expect(checkbox("News")).toBeEnabled());
  });

  it("searches by name or publisher", async () => {
    const { user } = render();
    const search = screen.getByRole("searchbox", { name: i18n.t("apps:bloatware.searchLabel") });

    await user.type(search, "solitaire");
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(rowOf("Microsoft Solitaire Collection")).toBeInTheDocument();

    // The search does not change the selection.
    expect(textOf(i18n.t("apps:bloatware.selected", { count: 5, selected: "3" }))).toBeInTheDocument();

    await user.clear(search);
    await user.type(search, "zzz");
    expect(await screen.findByText(i18n.t("apps:search.noMatch", { query: "zzz" }))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("apps:bloatware.noneFound"))).toBeInTheDocument();
  });

  it("shows the empty state and no footer when there is nothing to remove", () => {
    render([]);

    expect(screen.getByText(i18n.t("apps:bloatware.empty.title"))).toBeInTheDocument();
    expect(within(footer()).queryByRole("button")).not.toBeInTheDocument();
  });

  it("shows the controls without a loading state while the apps are read", () => {
    mockTauri({ apps_list: () => new Promise<AppxApp[]>(() => {}) });
    renderWithProviders(<Bloatware />, { language, pageScroll: true });

    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("apps:bloatware.empty.title"))).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: i18n.t("apps:bloatware.selectRecommended") })).toBeDisabled();
  });

  it("shows the backend error and reads the apps again on retry", async () => {
    const tauri = mockTauri({ apps_list: rejectWith("PowerShell failed") });
    const { user } = renderWithProviders(<Bloatware />, { language, pageScroll: true });

    expect(await screen.findByText("PowerShell failed")).toBeInTheDocument();
    tauri.on("apps_list", [news]);
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));

    expect(await screen.findByRole("checkbox", { name: /^News/ })).toBeChecked();
    expect(tauri.callsTo("apps_list")).toHaveLength(2);
  });
});
