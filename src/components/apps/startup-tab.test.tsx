import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import type { StartupItem } from "@/lib/types";
import { startupItem } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { StartupTab } from "./startup-tab";

const discord = startupItem();
const spotify = startupItem({ id: "hkcu-run:Spotify", name: "Spotify", enabled: false });
// Origins come from the backend already translated (e.g. "Pasta Inicializar" in pt-BR).
const steam = startupItem({ id: "hkcu-run:Steam", name: "Steam", protected: true, location: "Pasta Inicializar" });
// Store apps whose StartupTaskState is 3 (DisabledByPolicy) or 4 (EnabledByPolicy).
const teamsPolicy = startupItem({
  id: "appx:MSTeams",
  name: "Microsoft Teams",
  location: "Microsoft Store",
  enabled: true,
  managedByPolicy: true,
});
const phonePolicy = startupItem({
  id: "appx:YourPhone",
  name: "Phone Link",
  location: "Microsoft Store",
  enabled: false,
  managedByPolicy: true,
});

const switchFor = (name: string) => screen.getByRole("switch", { name });
/** Paragraph rendered by <Trans> from a translation with tags (`<num>1</num> of ...`): matched by its plain text. */
const textOf = (translation: string) => {
  const text = translation.replace(/<\/?\w+>/g, "");
  return screen.getByText((_, el) => el?.tagName === "P" && el.textContent === text);
};
const lockedName = (name: string, label: "protectedLabel" | "policyLabel") =>
  i18n.t("apps:startup.lock.ariaLabel", { name, reason: i18n.t(`apps:startup.lock.${label}`) });

describe.each(TEST_LANGUAGES)("StartupTab (%s)", (language) => {
  it("lists the startup programs by name with their origin, command and state", () => {
    renderWithProviders(<StartupTab />, { language, queryData: { startup: [spotify, discord] } });

    const rows = screen.getAllByRole("switch");
    expect(rows.map((s) => s.getAttribute("id"))).toEqual(["startup-hkcu-run:Discord", "startup-hkcu-run:Spotify"]);
    expect(switchFor("Discord")).toBeChecked();
    expect(switchFor("Spotify")).not.toBeChecked();
    expect(screen.getAllByText("HKCU Run")).toHaveLength(2);
    expect(screen.getAllByText(discord.command)[0]).toBeInTheDocument();
    expect(screen.getByText(i18n.t("common:status.enabled"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("common:status.disabled"))).toBeInTheDocument();
    // Summary: 1 of 2 start with Windows.
    expect(textOf(i18n.t("apps:startup.summary", { active: "1", total: "2" }))).toBeInTheDocument();
  });

  it("shows the empty state when nothing starts with Windows", () => {
    renderWithProviders(<StartupTab />, { language, queryData: { startup: [] } });

    expect(screen.getByText(i18n.t("apps:startup.empty.title"))).toBeInTheDocument();
  });

  it("shows the controls without a loading state while the list is read", () => {
    mockTauri({ startup_list: () => new Promise<StartupItem[]>(() => {}) });
    renderWithProviders(<StartupTab />, { language });

    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("apps:startup.empty.title"))).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: i18n.t("common:actions.refresh") })).toBeInTheDocument();
  });

  it("shows the backend error and reads the list again on retry", async () => {
    const tauri = mockTauri({ startup_list: rejectWith("Registry unavailable") });
    const { user } = renderWithProviders(<StartupTab />, { language });

    expect(await screen.findByText("Registry unavailable")).toBeInTheDocument();
    expect(screen.getByText(i18n.t("cleanup:queryStates.loadFailed"))).toBeInTheDocument();

    tauri.on("startup_list", [discord]);
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    expect(await screen.findByRole("switch", { name: "Discord" })).toBeChecked();
    expect(tauri.callsTo("startup_list")).toHaveLength(2);
  });

  it("refreshes the list on demand", async () => {
    const tauri = mockTauri({ startup_list: [discord, spotify] });
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [discord] } });

    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.refresh") }));
    expect(await screen.findByRole("switch", { name: "Spotify" })).toBeInTheDocument();
    expect(tauri.callsTo("startup_list")).toHaveLength(1);
  });

  it("turns a program off and on, with a toast for each", async () => {
    const tauri = mockTauri({ startup_set_enabled: ({ id, enabled }) => ({ ...discord, id, enabled }) });
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [discord] } });

    await user.click(switchFor("Discord"));
    expect(await screen.findByText(i18n.t("apps:startup.toast.disabled", { name: "Discord" }))).toBeInTheDocument();
    expect(switchFor("Discord")).not.toBeChecked();

    await user.click(switchFor("Discord"));
    expect(await screen.findByText(i18n.t("apps:startup.toast.enabled", { name: "Discord" }))).toBeInTheDocument();
    expect(switchFor("Discord")).toBeChecked();

    expect(tauri.callsTo("startup_set_enabled")).toEqual([
      { id: discord.id, enabled: false },
      { id: discord.id, enabled: true },
    ]);
    expect(queryClient.getQueryData(queries.startup.queryKey)).toEqual([discord]);
  });

  it("locks the switch while the change is in progress", async () => {
    let finish!: (item: StartupItem) => void;
    mockTauri({ startup_set_enabled: () => new Promise((resolve) => (finish = resolve)) });
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [discord, spotify] } });

    await user.click(switchFor("Discord"));
    // Optimistic: already off, but locked until the backend answers. The other rows stay free.
    expect(switchFor("Discord")).not.toBeChecked();
    expect(switchFor("Discord")).toBeDisabled();
    expect(switchFor("Spotify")).toBeEnabled();

    finish({ ...discord, enabled: false });
    await waitFor(() => expect(switchFor("Discord")).toBeEnabled());
    expect(switchFor("Discord")).not.toBeChecked();
  });

  it("rolls the switch back and shows the backend error when the change fails", async () => {
    mockTauri({ startup_set_enabled: rejectWith("Access denied") });
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [discord] } });

    await user.click(switchFor("Discord"));

    expect(await screen.findByText(i18n.t("apps:startup.toast.toggleFailed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied")).toBeInTheDocument();
    await waitFor(() => expect(switchFor("Discord")).toBeChecked());
    expect(switchFor("Discord")).toBeEnabled();
  });

  it("keeps both rows locked until their own requests finish", async () => {
    let finishFirst!: (item: StartupItem) => void;
    let finishSecond!: (item: StartupItem) => void;
    const first = new Promise<StartupItem>((resolve) => (finishFirst = resolve));
    const second = new Promise<StartupItem>((resolve) => (finishSecond = resolve));
    mockTauri({ startup_set_enabled: ({ id }) => (id === discord.id ? first : second) });
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [discord, spotify] } });

    await user.click(switchFor("Discord"));
    await user.click(switchFor("Spotify"));
    await waitFor(() => expect(switchFor("Spotify")).toBeDisabled());
    expect(switchFor("Discord")).toBeDisabled();

    finishSecond({ ...spotify, enabled: true });
    await waitFor(() => expect(switchFor("Spotify")).toBeEnabled());
    expect(switchFor("Discord")).toBeDisabled();
    finishFirst({ ...discord, enabled: false });
    await waitFor(() => expect(switchFor("Discord")).toBeEnabled());
  });

  it("keeps a successful concurrent change when another row rolls back", async () => {
    let failFirst!: (error: unknown) => void;
    const first = new Promise<StartupItem>((_, reject) => (failFirst = reject));
    const updatedSpotify = { ...spotify, enabled: true };
    mockTauri({ startup_set_enabled: ({ id }) => (id === discord.id ? first : updatedSpotify) });
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [discord, spotify] } });

    await user.click(switchFor("Discord"));
    await user.click(switchFor("Spotify"));
    await screen.findByText(i18n.t("apps:startup.toast.enabled", { name: "Spotify" }));

    failFirst("Access denied");
    await screen.findByText(i18n.t("apps:startup.toast.toggleFailed"));
    await waitFor(() => expect(switchFor("Discord")).toBeChecked());
    expect(switchFor("Spotify")).toBeChecked();
  });

  it("never lets anti-cheats or Steam be turned off, and says why", async () => {
    const tauri = mockTauri({});
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [steam] } });

    const toggle = switchFor(lockedName("Steam", "protectedLabel"));
    expect(toggle).toBeDisabled();
    expect(toggle).toBeChecked();
    expect(screen.getByText(i18n.t("apps:startup.lock.protected"))).toBeInTheDocument();
    expect(screen.getByText("Pasta Inicializar")).toBeInTheDocument();

    await user.click(toggle);
    expect(tauri.callsTo("startup_set_enabled")).toEqual([]);
  });

  it("disables Store apps whose startup is set by policy (states 3 and 4), keeping their state", async () => {
    const tauri = mockTauri({});
    const { user } = renderWithProviders(<StartupTab />, {
      language,
      queryData: { startup: [teamsPolicy, phonePolicy, discord] },
    });

    const enabledByPolicy = switchFor(lockedName("Microsoft Teams", "policyLabel"));
    const disabledByPolicy = switchFor(lockedName("Phone Link", "policyLabel"));
    expect(enabledByPolicy).toBeDisabled();
    expect(enabledByPolicy).toBeChecked();
    expect(disabledByPolicy).toBeDisabled();
    expect(disabledByPolicy).not.toBeChecked();
    expect(screen.getAllByText(i18n.t("apps:startup.lock.policy"))).toHaveLength(2);
    expect(screen.getAllByText("Microsoft Store")).toHaveLength(2);
    // A regular item in the same list is not locked.
    expect(switchFor("Discord")).toBeEnabled();

    await user.click(enabledByPolicy);
    await user.click(disabledByPolicy);
    expect(tauri.callsTo("startup_set_enabled")).toEqual([]);
  });

  it("shows the full command in a tooltip", async () => {
    const { user } = renderWithProviders(<StartupTab />, { language, queryData: { startup: [discord] } });

    await user.hover(screen.getByText(discord.command));
    const tooltip = await screen.findByRole("tooltip");
    expect(within(tooltip).getByText(discord.command)).toBeInTheDocument();
  });
});
