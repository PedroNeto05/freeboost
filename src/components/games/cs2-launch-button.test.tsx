// The floating "Open CS2" button. jsdom does no layout: what guarantees it never covers the interface is the
// structure (outside every scrolling container), which is what these tests check.
import { act, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import App from "@/App";
import i18n, { type Language } from "@/lib/i18n";
import { mutationKeys, prefetchAll, queryClient } from "@/lib/queries";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { useNavigation } from "@/stores/navigation";
import { bootMocks } from "@/test/boot";
import { cs2benchStatus, cs2Blocker, cs2ReadyStatus } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith, type TauriMocks } from "@/test/tauri";

async function renderCs2(mocks: TauriMocks = {}, language: Language = "en") {
  const tauri = mockTauri({ ...bootMocks(), cs2bench_status: cs2ReadyStatus(), ...mocks });
  prefetchAll();
  await waitFor(() => expect(queryClient.isFetching()).toBe(0));
  const rendered = renderWithProviders(<App />, { language });
  act(() => useNavigation.getState().setPage("cs2"));
  return { tauri, ...rendered };
}

const button = () => screen.getByRole("button", { name: i18n.t("cs2bench:play.button") });
const queryButton = () => screen.queryByRole("button", { name: i18n.t("cs2bench:play.button") });

describe.each(TEST_LANGUAGES)("Open CS2 button (%s)", (language) => {
  it("is on every tab, outside what scrolls", async () => {
    const { user } = await renderCs2({}, language);
    for (const tab of ["video", "windows", "latency", "inGame"] as const) {
      await user.click(
        screen.getByRole("tab", {
          name: i18n.t(`games:cs2.tabs.${tab}`),
        }),
      );
      expect(button()).toBeEnabled();
      // Regression guard for "never covers the interface": inside the scroller it would sit over the content.
      expect(button().closest("[data-page-scroll]")).toBeNull();
      expect(button().closest(".overflow-y-auto")).toBeNull();
    }
  });

  it("opens once on a double click, showing it is busy, then says so", async () => {
    let finish!: () => void;
    const { tauri, user } = await renderCs2(
      { cs2_launch: () => new Promise<void>((resolve) => (finish = resolve)) },
      language,
    );

    await user.dblClick(button());
    await waitFor(() => expect(button()).toHaveAttribute("aria-busy", "true"));
    expect(button()).toBeDisabled();
    expect(tauri.callsTo("cs2_launch")).toHaveLength(1);

    await act(async () => finish());
    // The test wrapper has its own Toaster besides the one of App.
    expect((await screen.findAllByText(i18n.t("cs2bench:play.opened"))).length).toBeGreaterThan(0);
    await waitFor(() => expect(button()).toBeEnabled());
  });

  it("shows why it could not open", async () => {
    const { user } = await renderCs2({ cs2_launch: rejectWith("Open Steam first") }, language);
    await user.click(button());
    expect((await screen.findAllByText("Open Steam first")).length).toBeGreaterThan(0);
    expect(screen.getAllByText(i18n.t("cs2bench:play.failed")).length).toBeGreaterThan(0);
  });
});

describe("Open CS2 button", () => {
  it("leaves with the CS2 screen", async () => {
    await renderCs2();
    act(() => useNavigation.getState().setPage("games"));
    expect(queryButton()).toBeNull();
  });

  it("is absent, with no reserved space, when CS2 is not installed", async () => {
    await renderCs2({ cs2bench_status: { ...cs2benchStatus(), installed: false } });
    expect(queryButton()).toBeNull();
    expect(document.querySelector(".h-17")).toBeNull();
  });

  it("stays enabled when the status was read with CS2 open, since the game may have closed", async () => {
    // Nothing polls the status: only the backend, at click time, knows whether the game is open.
    const { tauri, user } = await renderCs2({
      cs2bench_status: cs2ReadyStatus({ blockers: [cs2Blocker({ id: "cs2Open", message: "Close CS2." })] }),
      cs2_launch: undefined,
    });
    await user.click(button());
    expect(tauri.callsTo("cs2_launch")).toHaveLength(1);
  });

  it("is disabled while a benchmark runs", async () => {
    await renderCs2();
    act(() => useCs2BenchStore.setState({ phase: "running" }));
    expect(button()).toBeDisabled();
  });

  it("is disabled while the CS2 files are being written", async () => {
    await renderCs2();
    let finish!: () => void;
    act(() => {
      void queryClient
        .getMutationCache()
        .build(queryClient, {
          mutationKey: mutationKeys.cs2Files,
          mutationFn: () => new Promise<void>((resolve) => (finish = resolve)),
        })
        .execute(undefined);
    });
    await waitFor(() => expect(button()).toBeDisabled());
    await act(async () => finish());
    await waitFor(() => expect(button()).toBeEnabled());
  });
});
