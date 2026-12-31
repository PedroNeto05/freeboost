import { mockIPC } from "@tauri-apps/api/mocks";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import { formatDelta } from "@/lib/cs2bench";
import { formatDuration, formatHz, formatUnixDateTime } from "@/lib/format";
import i18n from "@/lib/i18n";
import {
  CS2BENCH_FULL_PROGRESS_EVENT,
  type Cs2FullBenchPlan,
  type Cs2FullBenchReport,
  type Cs2FullBenchRound,
  type Cs2FullBenchSetting,
  type Cs2FullBenchStage,
} from "@/lib/types";
import { cs2FullBenchPercent, useCs2FullBench } from "@/stores/cs2-full-bench";
import { useNavigation } from "@/stores/navigation";
import { operationPercent, useOperationProgress } from "@/stores/operation-progress";
import {
  cs2benchStatus,
  cs2FullPlan,
  cs2Pending,
  cs2Profile,
  cs2ReadyStatus,
  cs2Screen,
  cs2VideoSetting,
} from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { Cs2BenchDialogs, Cs2CloseGuard } from "./cs2-bench-dialogs";
import { Cs2BenchSection } from "./cs2-bench-section";
import { FullBenchButton, FullBenchPanel } from "./cs2-full-bench";

const fps = { avgFps: 200, p1Fps: 110, frames: null };
const baseReading = {
  gpuPercent: null,
  gpuTemperature: null,
  gpuHotspot: null,
  gpuClock: null,
  gpuPower: null,
  vramPercent: null,
  vramUsedBytes: null,
  vramTotalBytes: null,
  cpuPercent: null,
  cpuThreads: [],
  ramFree: null,
  committed: null,
  pageReads: null,
};

function makeRound(overrides: Partial<Cs2FullBenchRound> = {}): Cs2FullBenchRound {
  return {
    screen: {
      displayMode: "fullscreen",
      width: 1920,
      height: 1080,
      aspect: 1,
      refreshRate: { value: "144/1", hz: 144 },
      resolutions: [],
    },
    settings: [{ key: "setting.msaa_samples", value: "0" }],
    fps,
    maxFps: null,
    minFps: null,
    discarded: false,
    samples: 30,
    reading: baseReading,
    ...overrides,
  };
}

function makeReport(overrides: Partial<Cs2FullBenchReport> = {}): Cs2FullBenchReport {
  return {
    level: "quick",
    finishedAt: 1_760_000_000,
    partial: false,
    plannedConfigs: 3,
    conclusion: "cpu",
    inconsistentStages: [],
    monitorHz: null,
    monitor: null,
    stages: [{ stage: "normal", fps, rounds: [] }],
    normalIsLight: false,
    heavyBelowGpuLimit: true,
    lowRam: false,
    hotGpu: false,
    vramFull: null,
    crossover: null,
    settingImpacts: [],
    ...overrides,
  };
}

const CORE_STAGES: readonly Cs2FullBenchStage[] = ["normal", "light", "heavy"];

// Seis rodadas com resoluções e proporções distintas: 1280x960 (4:3), 1024x768 (4:3), 1920x1080 (16:9).
const sixRounds: Cs2FullBenchReport = makeReport({
  stages: CORE_STAGES.map((stage, s) => {
    const dims =
      stage === "normal"
        ? { width: 1280, height: 960, aspect: 0 }
        : stage === "light"
          ? { width: 1024, height: 768, aspect: 0 }
          : { width: 1920, height: 1080, aspect: 1 };
    return {
      stage,
      fps,
      rounds: [1, 2].map((r) => {
        const n = s * 2 + r;
        return makeRound({
          screen: {
            displayMode: "fullscreen",
            ...dims,
            refreshRate: { value: `${60 + n}/1`, hz: 60 + n },
            resolutions: [],
          },
          settings: [{ key: "setting.msaa_samples", value: n === 6 ? null : `${n}` }],
          fps: { avgFps: 100 + n, p1Fps: 50 + n, frames: null },
          samples: 20 + n,
        });
      }),
    };
  }),
});

const labels = ({ rounds }: { rounds: Cs2FullBenchSetting[][] }) =>
  rounds.map((settings) =>
    settings.map((s) => ({ ...s, label: "MSAA", value: s.value === null ? null : `MSAA-${s.value}` })),
  );

const otherConclusions = [
  "gpu",
  "balanced",
  "fpsCap",
  "gpuUnderLoad",
  "missingTelemetry",
  "inconsistent",
  "noContrast",
] as const satisfies readonly Cs2FullBenchReport["conclusion"][];

const fullButton = () => screen.getByRole("button", { name: i18n.t("cs2bench:full.button") });
const dialog = () => screen.getByRole("dialog", { name: i18n.t("cs2bench:full.button") });

const roundName = (n: number, stage: Cs2FullBenchStage = CORE_STAGES[Math.floor((n - 1) / 2)]!) =>
  i18n.t("cs2bench:full.roundName", {
    round: `${n}`,
    stage: i18n.t(`cs2bench:full.stage.${stage}`),
  });
const roundRow = (n: number, stage?: Cs2FullBenchStage) =>
  screen.getByRole("button", { name: (name) => name.startsWith(roundName(n, stage)) });
const section = (key: "config" | "readings") => screen.getByRole("button", { name: i18n.t(`cs2bench:full.${key}`) });
const valueOf = (label: string) => screen.getByText(label, { selector: "dt" }).nextElementSibling;
const colHeader = (name: string) => screen.getByRole("columnheader", { name });
const sortButton = (name: string) => within(colHeader(name)).getByRole("button");
const resFilter = () => screen.getByRole("combobox", { name: i18n.t("cs2bench:full.filters.resolution") });
const aspectFilter = () => screen.getByRole("combobox", { name: i18n.t("cs2bench:full.filters.aspect") });
// Only the round rows start with "Round N ·".
const visibleRoundNumbers = () =>
  screen.getAllByRole("button").flatMap((b) => {
    const number = b.textContent?.match(/^\D+(\d+) · /)?.[1];
    return number ? [Number(number)] : [];
  });

describe.each(TEST_LANGUAGES)("Full benchmark (%s)", (language) => {
  it("previews only round changes, applies on confirmation, and refreshes Video after applying and reverting", async () => {
    const before = cs2Screen();
    const after = cs2Screen({ width: 1920, height: 1080, aspect: 1, refreshRate: { value: "60/1", hz: 60 } });
    const settings = [
      { key: "setting.msaa_samples", value: "4" },
      { key: "setting.mat_vsync", value: "0" },
    ];
    const normal = makeRound({ screen: before, settings: [{ ...settings[0], value: null }] });
    const tested = makeRound({ screen: after, settings });
    const report = makeReport({
      monitor: { rating: "dips", hz: 60, targetAvg: 75, targetP1: 60, recommendedStage: "light" },
      stages: [
        { stage: "normal", fps, rounds: [normal] },
        { stage: "light", fps, rounds: [tested] },
      ],
    });
    const initial = cs2ReadyStatus({
      fullReport: report,
      screen: before,
      videoSettings: [{ ...settings[0], value: "0" }, settings[1]],
      profiles: [
        cs2Profile({
          settings: [
            cs2VideoSetting({
              key: settings[0].key,
              label: "MSAA",
              valueLabel: "MSAA-0",
              currentValueLabel: "MSAA-0",
              options: [
                { value: "0", label: "MSAA-0" },
                { value: "4", label: "MSAA-4" },
              ],
            }),
          ],
        }),
      ],
    });
    const updated = {
      ...initial,
      screen: after,
      videoSettings: settings,
      videoBackupAt: 1_760_000_000,
      profiles: initial.profiles.map((p) => ({
        ...p,
        settings: p.settings.map((s) =>
          s.key === "setting.msaa_samples" ? cs2VideoSetting({ ...s, currentValueLabel: "MSAA-4" }) : s,
        ),
      })),
    };
    const tauri = mockTauri({
      cs2bench_status: initial,
      cs2bench_results: [],
      list_tweaks: [],
      list_profiles: [],
      cs2bench_full_labels: ({ rounds }) =>
        labels({ rounds }).map((round) =>
          round.map((label) => (label.key === settings[1].key ? { ...label, label: "V-Sync" } : label)),
        ),
      cs2bench_apply_video: () => {
        tauri.on("cs2bench_status", updated);
        return { ok: true, message: "Video settings applied" };
      },
      cs2bench_revert_video: () => {
        tauri.on("cs2bench_status", initial);
        return { ok: true, message: "Video settings reverted" };
      },
    });
    const { user } = renderWithProviders(<Cs2BenchSection />, {
      language,
      queryData: { cs2bench: initial, cs2benchResults: [], tweaks: [], profiles: [] },
    });
    const result = within(screen.getByRole("region", { name: i18n.t("cs2bench:full.result") }));
    const applyLabel = i18n.t("common:actions.apply");
    expect(result.getByRole("button", { name: applyLabel })).toHaveAttribute("data-variant", "default");
    expect(result.getAllByRole("button", { name: applyLabel })).toHaveLength(1);
    await user.click(roundRow(1, "normal"));
    await user.click(section("config"));
    expect(result.getAllByRole("button", { name: applyLabel })).toHaveLength(1);
    await user.click(roundRow(1, "normal"));
    await user.click(roundRow(2, "light"));
    await user.click(section("config"));
    const rowArea = within(result.getByRole("region", { name: i18n.t("cs2bench:full.roundsTitle") }));
    const open = () => user.click(rowArea.getByRole("button", { name: applyLabel }));
    await open();
    const confirm = within(screen.getByRole("alertdialog", { name: i18n.t("cs2bench:full.applyTitle") }));
    expect(confirm.getByText("1280×960 → 1920×1080")).toBeVisible();
    expect(confirm.getByText("144 Hz → 60 Hz")).toBeVisible();
    expect(confirm.queryByText(i18n.t("cs2bench:screen.displayMode"))).not.toBeInTheDocument();
    expect(confirm.queryByText("V-Sync")).not.toBeInTheDocument();
    expect(confirm.getByText("MSAA-0 → MSAA-4")).toBeVisible();
    expect(confirm.getAllByRole("term")).toHaveLength(4);
    await user.click(confirm.getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(0);
    await user.click(result.getAllByRole("button", { name: applyLabel })[0]);
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: applyLabel }));
    expect(tauri.callsTo("cs2bench_apply_video")).toEqual([
      {
        request: {
          videoTarget: initial.videoTarget,
          round: {
            screen: { displayMode: "fullscreen", width: 1920, height: 1080, aspect: 1, refreshRate: "60/1" },
            settings,
          },
        },
      },
    ]);
    const inUse = i18n.t("cs2bench:full.inUse");
    for (const button of await result.findAllByRole("button", { name: inUse })) expect(button).toBeDisabled();
    expect(result.getAllByRole("button", { name: inUse })).toHaveLength(2);
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:profile.settings") }));
    expect(screen.getByText(i18n.t("cs2bench:profile.currentValue", { value: "MSAA-4" }))).toBeVisible();
    expect(screen.getByText(i18n.t("cs2bench:profile.currentValue", { value: "1920x1080" }))).toBeVisible();
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:revert.button") }));
    expect(await rowArea.findByRole("button", { name: applyLabel })).toBeEnabled();
    expect(screen.getByText(i18n.t("cs2bench:profile.currentValue", { value: "1280x960" }))).toBeVisible();
    expect(result.queryByRole("button", { name: inUse })).not.toBeInTheDocument();
    expect(tauri.callsTo("cs2bench_revert_video")).toEqual([{ videoTarget: initial.videoTarget }]);
  });

  it("warns about crosshair size on round apply only when resolution height changes", async () => {
    const current = cs2Screen({ width: 1440, height: 1080, aspect: 0 });
    const sameHeightGraphics = makeRound({
      screen: current,
      settings: [{ key: "setting.msaa_samples", value: "4" }],
    });
    const sameHeightWidth = makeRound({
      screen: cs2Screen({ width: 1920, height: 1080, aspect: 1 }),
      settings: [{ key: "setting.msaa_samples", value: "0" }],
    });
    const differentHeight = makeRound({
      screen: cs2Screen({ width: 1024, height: 768, aspect: 0 }),
      settings: [{ key: "setting.msaa_samples", value: "0" }],
    });
    const report = makeReport({
      stages: [
        { stage: "normal", fps, rounds: [sameHeightGraphics] },
        { stage: "light", fps, rounds: [sameHeightWidth] },
        { stage: "heavy", fps, rounds: [differentHeight] },
      ],
    });
    const status = cs2ReadyStatus({
      screen: current,
      videoSettings: [{ key: "setting.msaa_samples", value: "0" }],
    });
    mockTauri({ cs2bench_full_labels: labels });
    const { user, rerender } = renderWithProviders(
      <FullBenchPanel
        restorePending={false}
        rounds={2}
        savedReport={report}
        application={{ status, disabled: false, apply: () => {} }}
      />,
      { language },
    );
    const applyLabel = i18n.t("common:actions.apply");
    const warning = i18n.t("cs2bench:screen.crosshairWarning");
    const openRoundConfirm = async (n: number, stage: Cs2FullBenchStage) => {
      await user.click(roundRow(n, stage));
      await user.click(section("config"));
      await user.click(screen.getByRole("button", { name: applyLabel }));
      return within(screen.getByRole("alertdialog", { name: i18n.t("cs2bench:full.applyTitle") }));
    };
    const closeRound = async (n: number, stage: Cs2FullBenchStage) => {
      await user.click(
        within(screen.getByRole("alertdialog")).getByRole("button", { name: i18n.t("common:actions.cancel") }),
      );
      await user.click(roundRow(n, stage));
    };

    // Only graphics changed (same 1440x1080): no warning.
    const graphicsConfirm = await openRoundConfirm(1, "normal");
    expect(graphicsConfirm.queryByText(warning)).not.toBeInTheDocument();
    await closeRound(1, "normal");

    // Width and aspect changed, height stayed 1080: no warning.
    const widthConfirm = await openRoundConfirm(2, "light");
    expect(widthConfirm.queryByText(warning)).not.toBeInTheDocument();
    await closeRound(2, "light");

    // Height changed (1080 -> 768): warning appears.
    const heightConfirm = await openRoundConfirm(3, "heavy");
    expect(heightConfirm.getByText(warning)).toBeVisible();

    // Unknown current screen: warning disappears even if the dialog is open, and Apply is disabled.
    rerender(
      <FullBenchPanel
        restorePending={false}
        rounds={2}
        savedReport={report}
        application={{ status: { ...status, screen: null }, disabled: false, apply: () => {} }}
      />,
    );
    expect(within(screen.getByRole("alertdialog")).queryByText(warning)).not.toBeInTheDocument();
    await user.click(
      within(screen.getByRole("alertdialog")).getByRole("button", { name: i18n.t("common:actions.cancel") }),
    );
    expect(screen.getByRole("button", { name: applyLabel })).toBeDisabled();
    expect(screen.queryByText(warning)).not.toBeInTheDocument();
  });

  it("keeps 26 rounds in a focusable scroll area below the headers and filters", async () => {
    const report = makeReport({
      stages: sixRounds.stages.map((stage, index) => ({
        ...stage,
        rounds: Array.from({ length: index === 0 ? 10 : 8 }, () => stage.rounds[0]!),
      })),
    });
    mockTauri({ cs2bench_full_labels: labels });
    const { user } = renderWithProviders(<FullBenchPanel restorePending={false} rounds={2} savedReport={report} />, {
      language,
    });
    const area = screen.getByRole("region", { name: i18n.t("cs2bench:full.roundsTitle") });
    // Sem `relative`, os textos sr-only das linhas vazam da lista e sobra um vazio no cartão.
    expect(area).toHaveClass("relative", "max-h-[max(10rem,45vh)]");
    expect(area).toHaveAttribute("tabindex", "0");
    expect(within(area).getAllByRole("button")).toHaveLength(26);
    for (const control of [...screen.getAllByRole("columnheader"), resFilter(), aspectFilter()]) {
      expect(area).not.toContainElement(control);
    }
    await user.click(roundRow(1));
    expect(area).toContainElement(section("config"));
    area.scrollTop = 100;
    await user.click(sortButton(i18n.t("cs2bench:full.columns.average")));
    expect(area.scrollTop).toBe(0);
    area.scrollTop = 100;
    await user.click(aspectFilter());
    await user.click(screen.getByRole("option", { name: "4:3" }));
    expect(area.scrollTop).toBe(0);
  });

  it("requires acknowledgement when the full benchmark finishes and keeps the report", async () => {
    const report = makeReport();
    mockTauri({
      cs2bench_status: cs2benchStatus({ fullReport: report }),
      cs2bench_full_run: report,
      cs2bench_full_labels: labels,
    });
    const { user, container } = renderWithProviders(
      <>
        <Cs2BenchDialogs />
        <FullBenchPanel rounds={2} restorePending={false} savedReport={report} />
      </>,
      { language },
    );
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    act(() => useCs2FullBench.getState().run("account"));
    const noticeDialog = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:completion.title") });
    const summary = i18n.t("cs2bench:full.summary", { avg: "200", p1: "110" });
    expect(noticeDialog).toHaveAccessibleDescription(summary);
    await user.keyboard("{Escape}");
    fireEvent.pointerDown(container);
    fireEvent.click(container);
    expect(noticeDialog).toBeVisible();
    await user.click(within(noticeDialog).getByRole("button", { name: i18n.t("common:actions.close") }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(screen.getByText(summary)).toBeVisible();
    expect(useCs2FullBench.getState().report).toEqual(report);
  });

  it("shows a partial report and stop reason once, before the resume dialog", async () => {
    const report = makeReport({ partial: true, plannedConfigs: 6 });
    const reason = "CS2 lost focus during the retry.";
    const tauri = mockTauri({
      cs2bench_status: cs2benchStatus(),
      cs2bench_full_run: () => Promise.reject({ kind: "roundInterrupted", message: reason, report }),
      cs2bench_full_labels: labels,
    });
    const { user } = renderWithProviders(
      <>
        <Cs2BenchDialogs />
        <FullBenchPanel rounds={2} restorePending={false} />
      </>,
      { language, queryData: { cs2bench: cs2benchStatus() } },
    );
    tauri.on("cs2bench_status", cs2benchStatus({ pending: cs2Pending() }));
    act(() => useCs2FullBench.getState().run("account"));
    const noticeDialog = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:completion.partialTitle") });
    const partial = i18n.t("cs2bench:full.partial", { completed: "1", planned: "6" });
    expect(noticeDialog).toHaveAccessibleDescription(`${partial} ${reason}`);
    expect(screen.getAllByText(partial, { exact: false })).toHaveLength(1);
    expect(screen.getAllByText(reason, { exact: false })).toHaveLength(1);
    expect(screen.getAllByRole("alertdialog")).toHaveLength(1);
    await user.click(within(noticeDialog).getByRole("button", { name: i18n.t("common:actions.close") }));
    expect(screen.getByText(partial)).toBeVisible();
    expect(
      await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:resume.askTitle", { profile: "Competitive" }) }),
    ).toBeVisible();
  });

  it("shows a cancelled run's partial report without a completion dialog", async () => {
    const report = makeReport({ partial: true, plannedConfigs: 6 });
    mockTauri({
      cs2bench_status: cs2benchStatus(),
      cs2bench_full_run: () => Promise.reject({ kind: "cancelled", message: "Cancelled", report }),
      cs2bench_full_labels: labels,
    });
    renderWithProviders(
      <>
        <Cs2BenchDialogs />
        <FullBenchPanel rounds={2} restorePending={false} />
      </>,
      { language },
    );
    act(() => useCs2FullBench.getState().run("account"));
    expect(await screen.findByText(i18n.t("cs2bench:full.partial", { completed: "1", planned: "6" }))).toBeVisible();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("waits for the close guard before showing a failure without a report", async () => {
    let stop!: (error: unknown) => void;
    const tauri = mockTauri({
      cs2bench_status: cs2benchStatus(),
      cs2bench_full_run: () => new Promise((_, reject) => (stop = reject)),
    });
    const { user } = renderWithProviders(<Cs2BenchDialogs />, { language });
    act(() => useCs2FullBench.getState().run("account"));
    await waitFor(() => expect(tauri.callsTo("cs2bench_full_run")).toHaveLength(1));
    await tauri.emit("tauri://close-requested", undefined);
    const guard = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:close.title") });
    const reason = "CS2 did not open.";
    await act(async () => stop({ kind: "failed", message: reason }));
    expect(screen.getAllByRole("alertdialog")).toEqual([guard]);
    await user.click(within(guard).getByRole("button", { name: i18n.t("cs2bench:close.keepTesting") }));
    const noticeDialog = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:toast.stopped") });
    expect(noticeDialog).toHaveAccessibleDescription(reason);
    expect(screen.getAllByText(reason)).toHaveLength(1);
  });
  const openReport = async (report: Cs2FullBenchReport) => {
    mockTauri({ cs2bench_full_labels: labels });
    const view = renderWithProviders(<FullBenchPanel restorePending={false} rounds={2} savedReport={report} />, {
      language,
    });
    await screen.findByRole("region", { name: i18n.t("cs2bench:full.result") });
    return view;
  };

  it("lets the player choose a level from the backend plan and sends it on confirm", async () => {
    const plan: Cs2FullBenchPlan = {
      quick: { configs: 3, rounds: 6 },
      detailed: { configs: 5, rounds: 10 },
      maximum: { configs: 11, rounds: 22 },
    };
    const tauri = mockTauri({ cs2bench_full_run: makeReport({ level: "detailed" }), cs2bench_full_labels: [] });
    const { user } = renderWithProviders(
      <>
        <FullBenchButton videoTarget="original-account" disabled={false} rounds={2} plan={plan} />
        <FullBenchPanel restorePending={false} rounds={2} />
      </>,
      { language },
    );

    await user.click(fullButton());
    const d = dialog();
    // Quick is default (6 rounds = 18 min); removed extra text is absent.
    expect(d).toHaveTextContent(i18n.t("cs2bench:full.intro", { minutes: "18" }));
    expect(within(d).getByRole("radio", { name: i18n.t("cs2bench:full.level.quick.title") })).toBeChecked();
    expect(d).toHaveTextContent(i18n.t("cs2bench:full.level.detailed.description", { rounds: "10", minutes: "30" }));
    expect(d).toHaveTextContent(i18n.t("cs2bench:full.level.maximum.description", { rounds: "22", minutes: "66" }));

    // Cancelling or Escape sends nothing.
    await user.click(within(d).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("cs2bench_full_run")).toEqual([]);
    await user.click(fullButton());
    await user.keyboard("{Escape}");
    expect(tauri.callsTo("cs2bench_full_run")).toEqual([]);

    // Picking Detailed updates the intro time and sends level: "detailed".
    await user.click(fullButton());
    await user.click(within(dialog()).getByRole("radio", { name: i18n.t("cs2bench:full.level.detailed.title") }));
    expect(dialog()).toHaveTextContent(i18n.t("cs2bench:full.intro", { minutes: "30" }));
    await user.click(within(dialog()).getByRole("button", { name: i18n.t("cs2bench:full.confirm") }));

    await screen.findByRole("heading", { name: i18n.t("cs2bench:full.verdict.cpu.title") });
    expect(tauri.callsTo("cs2bench_full_run")).toEqual([{ videoTarget: "original-account", level: "detailed" }]);
    expect(tauri.callsTo("cs2bench_run")).toEqual([]);
  });

  it.each(otherConclusions)("shows the title and action for %s", async (conclusion) => {
    await openReport(makeReport({ conclusion }));
    const report = within(screen.getByRole("region", { name: i18n.t("cs2bench:full.result") }));
    expect(report.getByRole("heading", { name: i18n.t(`cs2bench:full.verdict.${conclusion}.title`) })).toBeVisible();
    expect(report.getByText(i18n.t(`cs2bench:full.verdict.${conclusion}.action`))).toBeVisible();
  });

  it("names the inconsistent stage without blaming a cause and shows discarded rounds", async () => {
    const inconsistentReport = makeReport({
      conclusion: "inconsistent",
      inconsistentStages: ["normal"],
      monitorHz: 144,
      monitor: null,
      stages: [
        {
          stage: "normal",
          fps: { avgFps: 140, p1Fps: 70, frames: null },
          rounds: [
            makeRound({ fps: { avgFps: 100, p1Fps: 40, frames: null }, discarded: true }),
            makeRound({ fps: { avgFps: 140, p1Fps: 70, frames: null } }),
            makeRound({ fps: { avgFps: 141, p1Fps: 71, frames: null } }),
          ],
        },
      ],
    });
    await openReport(inconsistentReport);

    expect(
      screen.getByText(
        i18n.t("cs2bench:full.verdict.inconsistent.stages", { stages: i18n.t("cs2bench:full.stage.normal") }),
      ),
    ).toBeVisible();
    expect(roundRow(1, "normal")).toHaveTextContent(i18n.t("cs2bench:full.discarded"));
    expect(roundRow(1, "normal")).toHaveTextContent("100");
    expect(roundRow(2, "normal")).not.toHaveTextContent(i18n.t("cs2bench:full.discarded"));
  });

  it("renders monitor target as headline, keeps Balanced non-contradictory, and shows best tested config", async () => {
    // 1) Headroom: monitor headline, keep action, limit shown below without recommending changes.
    const headroom = makeReport({
      conclusion: "gpu",
      monitorHz: 144,
      monitor: { rating: "headroom", hz: 144, targetAvg: 180, targetP1: 144, recommendedStage: null },
      stages: [{ stage: "normal", fps: { avgFps: 210, p1Fps: 155, frames: null }, rounds: [makeRound()] }],
    });
    const { unmount } = await openReport(headroom);
    expect(screen.getByRole("heading", { name: i18n.t("cs2bench:full.monitor.headroom") })).toBeVisible();
    expect(screen.getByText(i18n.t("cs2bench:full.monitor.keep"))).toBeVisible();
    expect(
      screen.getByText(i18n.t("cs2bench:full.summaryWithHz", { avg: "210", p1: "155", hz: formatHz(144) })),
    ).toBeVisible();
    expect(screen.getByText(`${i18n.t("cs2bench:full.verdict.gpu.title")}.`)).toBeVisible();
    expect(screen.queryByText(i18n.t("cs2bench:full.verdict.gpu.action"))).not.toBeInTheDocument();
    unmount();

    // 2) Balanced below 144 Hz with a recommended tested stage.
    const below = makeReport({
      level: "detailed",
      plannedConfigs: 6,
      conclusion: "balanced",
      monitorHz: 144,
      monitor: { rating: "below", hz: 144, targetAvg: 180, targetP1: 144, recommendedStage: "nativeLow" },
      stages: [
        { stage: "normal", fps: { avgFps: 110, p1Fps: 70, frames: null }, rounds: [makeRound()] },
        { stage: "nativeLow", fps: { avgFps: 190, p1Fps: 150, frames: null }, rounds: [makeRound()] },
      ],
    });
    const view2 = await openReport(below);
    expect(
      screen.getByRole("heading", { name: i18n.t("cs2bench:full.monitor.below", { hz: formatHz(144) }) }),
    ).toBeVisible();
    expect(
      screen.getByText(
        i18n.t("cs2bench:full.monitor.recommended", {
          stage: i18n.t("cs2bench:full.stage.nativeLow"),
          avg: "190",
          p1: "150",
          targetAvg: "180",
          targetP1: "144",
        }),
      ),
    ).toBeVisible();
    expect(screen.getByText(`${i18n.t("cs2bench:full.verdict.balanced.title")}.`, { exact: false })).toBeVisible();
    expect(screen.getByText(i18n.t("cs2bench:full.verdict.balanced.action"), { exact: false })).toBeVisible();
    view2.unmount();

    // 3) Dips with no tested config meeting the target.
    const noneMet = makeReport({
      conclusion: "cpu",
      monitorHz: 240,
      monitor: { rating: "dips", hz: 240, targetAvg: 300, targetP1: 240, recommendedStage: null },
      stages: [{ stage: "normal", fps: { avgFps: 260, p1Fps: 180, frames: null }, rounds: [makeRound()] }],
    });
    await openReport(noneMet);
    expect(
      screen.getByRole("heading", { name: i18n.t("cs2bench:full.monitor.dips", { hz: formatHz(240) }) }),
    ).toBeVisible();
    expect(
      screen.getByText(i18n.t("cs2bench:full.monitor.noneMet", { targetAvg: "300", targetP1: "240" })),
    ).toBeVisible();
  });

  it("shows crossover, setting impacts, partial notice, lowRam text and sampling info popover", async () => {
    const maxReport = makeReport({
      level: "maximum",
      partial: true,
      plannedConfigs: 13,
      lowRam: true,
      crossover: {
        resolutionTested: true,
        resolutionDeltaPct: 18.5,
        graphicsTested: true,
        graphicsDeltaPct: null,
      },
      settingImpacts: [
        { stage: "heavyNoMsaa", avgDeltaPct: 24, p1DeltaPct: 19.5 },
        { stage: "heavyLowShadows", avgDeltaPct: null, p1DeltaPct: null },
      ],
      stages: sixRounds.stages,
    });
    const { user } = await openReport(maxReport);

    expect(screen.getByText(i18n.t("cs2bench:full.partial", { completed: "3", planned: "13" }))).toBeVisible();
    expect(screen.getByText(i18n.t("cs2bench:full.lowRam"))).toBeVisible();
    expect(screen.getByRole("heading", { name: i18n.t("cs2bench:full.crossover.title") })).toBeVisible();
    expect(screen.getByText(formatDelta(18.5))).toBeVisible();
    expect(screen.getByRole("heading", { name: i18n.t("cs2bench:full.impacts.title") })).toBeVisible();
    expect(screen.getByText(i18n.t("cs2bench:full.setting.heavyNoMsaa"))).toBeVisible();
    expect(screen.getByText(formatDelta(24))).toBeVisible();
    expect(screen.getByText(formatDelta(19.5))).toBeVisible();
    expect(screen.getAllByText(i18n.t("cs2bench:full.noClearDiff"))).toHaveLength(2);

    // Sampling note lives inside the "i" popover next to Round details.
    expect(screen.queryByText(i18n.t("cs2bench:full.samplingMissing"))).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:full.samplingInfo") }));
    expect(await screen.findByText(i18n.t("cs2bench:full.samplingMissing"))).toBeVisible();
  });

  it("shows a saved report with date/time on reopen and keeps it when a new run cancels early", async () => {
    let fail!: (error: unknown) => void;
    const tauri = mockTauri({
      cs2bench_full_labels: labels,
      cs2bench_full_run: () => new Promise((_, reject) => (fail = reject)),
      cs2bench_full_cancel: () => fail({ kind: "cancelled", message: "Stopped" }),
    });
    const saved = makeReport({
      finishedAt: 1_760_123_456,
      conclusion: "gpu",
      stages: sixRounds.stages,
    });
    const { user } = renderWithProviders(
      <>
        <FullBenchButton videoTarget="account" disabled={false} rounds={2} plan={cs2FullPlan()} />
        <FullBenchPanel restorePending={false} rounds={2} savedReport={saved} />
      </>,
      { language },
    );

    expect(screen.getByRole("heading", { name: i18n.t("cs2bench:full.verdict.gpu.title") })).toBeVisible();
    expect(screen.getByText(formatUnixDateTime(saved.finishedAt))).toBeVisible();

    await user.click(fullButton());
    await user.click(within(dialog()).getByRole("button", { name: i18n.t("cs2bench:full.confirm") }));
    await waitFor(() => expect(tauri.callsTo("cs2bench_full_run")).toHaveLength(1));
    const bar = screen.getByRole("progressbar", { name: i18n.t("cs2bench:full.button") });
    expect(bar).not.toHaveAttribute("aria-valuenow");
    await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
      stage: "normal",
      round: 1,
      totalRounds: 6,
      phase: "benchmarking",
      elapsedSeconds: 30,
      needsFocus: false,
    });
    expect(bar).toHaveAttribute("aria-valuenow", "0");
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.cancel") }));

    // Previous saved report returns after early cancel.
    expect(await screen.findByRole("heading", { name: i18n.t("cs2bench:full.verdict.gpu.title") })).toBeVisible();
  });

  it("shows the saved report when it is newer than the one from this session", async () => {
    mockTauri({
      cs2bench_full_run: makeReport({ conclusion: "cpu", finishedAt: 100 }),
      cs2bench_full_labels: labels,
    });
    const saved = makeReport({ conclusion: "gpu", finishedAt: 200 });
    renderWithProviders(<FullBenchPanel restorePending={false} rounds={2} savedReport={saved} />, { language });
    act(() => useCs2FullBench.getState().run("account"));
    await waitFor(() => expect(useCs2FullBench.getState().report).not.toBeNull());
    expect(await screen.findByRole("heading", { name: i18n.t("cs2bench:full.verdict.gpu.title") })).toBeVisible();
  });

  it("lists rounds with resolution, aspect, average, max and min (no 1% low on row) and expands independently", async () => {
    const unusual = makeReport({
      stages: [
        ...sixRounds.stages,
        {
          stage: "nativeLow",
          fps,
          rounds: [
            makeRound({
              screen: {
                displayMode: "fullscreen",
                width: 1000,
                height: 700,
                aspect: 0,
                refreshRate: { value: "60/1", hz: 60 },
                resolutions: [],
              },
              fps: { avgFps: 150, p1Fps: 80, frames: null },
              maxFps: 190,
              minFps: 95,
              samples: 25,
            }),
          ],
        },
      ],
    });
    const { user } = await openReport(unusual);

    const row1 = roundRow(1, "normal");
    expect(row1).toHaveAttribute("aria-expanded", "false");
    expect(row1).toHaveTextContent("1280×960 · 4:3");
    expect(row1).toHaveTextContent(`${i18n.t("cs2bench:full.columns.average")} 101`);
    expect(row1).toHaveTextContent(`${i18n.t("cs2bench:full.columns.max")} –`);
    expect(row1).toHaveTextContent(`${i18n.t("cs2bench:full.columns.min")} –`);
    expect(row1).not.toHaveTextContent(i18n.t("cs2bench:result.p1"));

    // Unusual resolution shows only width x height without aspect label.
    const row7 = roundRow(7, "nativeLow");
    expect(row7).toHaveTextContent("1000×700");
    expect(row7).not.toHaveTextContent("1000×700 ·");
    expect(row7).toHaveTextContent(`${i18n.t("cs2bench:full.columns.max")} 190`);
    expect(row7).toHaveTextContent(`${i18n.t("cs2bench:full.columns.min")} 95`);

    await user.click(roundRow(3, "light"));
    expect(roundRow(3, "light")).toHaveAttribute("aria-expanded", "true");
    expect(roundRow(2, "normal")).toHaveAttribute("aria-expanded", "false");
    expect(section("config")).toHaveAttribute("aria-expanded", "false");
    expect(section("readings")).toHaveAttribute("aria-expanded", "false");

    await user.click(section("config"));
    expect(valueOf(i18n.t("cs2bench:screen.resolution"))).toHaveTextContent("1024×768");
    expect(valueOf(i18n.t("cs2bench:screen.refreshRate"))).toHaveTextContent("63 Hz");
    await waitFor(() => expect(valueOf("MSAA")).toHaveTextContent("MSAA-3"));

    await user.click(section("readings"));
    expect(valueOf(i18n.t("cs2bench:full.numbers.samples"))).toHaveTextContent("23");
    expect(valueOf(i18n.t("cs2bench:result.avgFps"))).toHaveTextContent("103");
    expect(valueOf(i18n.t("cs2bench:result.p1"))).toHaveTextContent("53");

    // Multiple open rows by keyboard; missing setting value shows unavailable.
    roundRow(6, "heavy").focus();
    await user.keyboard("{Enter}");
    expect(roundRow(3, "light")).toHaveAttribute("aria-expanded", "true");
    expect(roundRow(6, "heavy")).toHaveAttribute("aria-expanded", "true");
    const configs = screen.getAllByRole("button", { name: i18n.t("cs2bench:full.config") });
    await user.click(configs[1]!);
    expect(screen.getAllByText("MSAA", { selector: "dt" })[1]?.nextElementSibling).toHaveTextContent(
      i18n.t("cs2bench:full.unavailable"),
    );
  });

  it("sorts by Average, Max, Min and Resolution with 3-click cycle, missing values last, preserving open state and numbering", async () => {
    const sortable = makeReport({
      stages: [
        {
          stage: "normal",
          fps,
          rounds: [
            makeRound({
              screen: {
                displayMode: "fullscreen",
                width: 1280,
                height: 960,
                aspect: 0,
                refreshRate: null,
                resolutions: [],
              },
              fps: { avgFps: 150, p1Fps: 90, frames: null },
              maxFps: null,
              minFps: 80,
            }),
            makeRound({
              screen: {
                displayMode: "fullscreen",
                width: 1920,
                height: 1080,
                aspect: 1,
                refreshRate: null,
                resolutions: [],
              },
              fps: { avgFps: 110, p1Fps: 70, frames: null },
              maxFps: 180,
              minFps: null,
            }),
          ],
        },
        {
          stage: "light",
          fps,
          rounds: [
            makeRound({
              screen: {
                displayMode: "fullscreen",
                width: 1024,
                height: 768,
                aspect: 0,
                refreshRate: null,
                resolutions: [],
              },
              fps: { avgFps: 220, p1Fps: 130, frames: null },
              maxFps: 260,
              minFps: 110,
            }),
            makeRound({
              screen: null,
              fps: { avgFps: 180, p1Fps: 100, frames: null },
              maxFps: 200,
              minFps: 95,
            }),
          ],
        },
      ],
    });
    const { user } = await openReport(sortable);

    // Open round 2 before sorting: it must stay open when reordered.
    const r2 = roundRow(2, "normal");
    await user.click(r2);
    expect(r2).toHaveAttribute("aria-expanded", "true");
    expect(visibleRoundNumbers()).toEqual([1, 2, 3, 4]);

    const avgLabel = i18n.t("cs2bench:full.columns.average");
    const maxLabel = i18n.t("cs2bench:full.columns.max");
    const resLabel = i18n.t("cs2bench:screen.resolution");

    // 1st click Average -> descending (220, 180, 150, 110 -> rounds 3, 4, 1, 2).
    expect(colHeader(avgLabel)).toHaveAttribute("aria-sort", "none");
    await user.click(sortButton(avgLabel));
    expect(colHeader(avgLabel)).toHaveAttribute("aria-sort", "descending");
    expect(visibleRoundNumbers()).toEqual([3, 4, 1, 2]);
    expect(roundRow(2, "normal")).toHaveAttribute("aria-expanded", "true");

    // 2nd click Average -> ascending (110, 150, 180, 220 -> rounds 2, 1, 4, 3).
    await user.click(sortButton(avgLabel));
    expect(colHeader(avgLabel)).toHaveAttribute("aria-sort", "ascending");
    expect(visibleRoundNumbers()).toEqual([2, 1, 4, 3]);
    expect(roundRow(2, "normal")).toHaveAttribute("aria-expanded", "true");

    // 3rd click Average -> back to test order (1, 2, 3, 4).
    await user.click(sortButton(avgLabel));
    expect(colHeader(avgLabel)).toHaveAttribute("aria-sort", "none");
    expect(visibleRoundNumbers()).toEqual([1, 2, 3, 4]);

    // Sort by Max: round 1 has null maxFps -> always last in BOTH desc and asc!
    await user.click(sortButton(maxLabel));
    expect(colHeader(maxLabel)).toHaveAttribute("aria-sort", "descending");
    expect(visibleRoundNumbers()).toEqual([3, 4, 2, 1]);
    await user.click(sortButton(maxLabel));
    expect(colHeader(maxLabel)).toHaveAttribute("aria-sort", "ascending");
    expect(visibleRoundNumbers()).toEqual([2, 4, 3, 1]);

    // Sort by Resolution (pixels): 1920x1080 (2), 1280x960 (1), 1024x768 (3), null (4 always last!).
    await user.click(sortButton(resLabel));
    expect(colHeader(resLabel)).toHaveAttribute("aria-sort", "descending");
    expect(visibleRoundNumbers()).toEqual([2, 1, 3, 4]);
    await user.click(sortButton(resLabel));
    expect(colHeader(resLabel)).toHaveAttribute("aria-sort", "ascending");
    expect(visibleRoundNumbers()).toEqual([3, 1, 2, 4]);
  });

  it("filters by resolution and aspect ratio, combines filters with sorting, and hides single-value filters", async () => {
    // Only one resolution/aspect -> neither filter appears.
    const single = makeReport({
      stages: [{ stage: "normal", fps, rounds: [makeRound(), makeRound()] }],
    });
    const first = await openReport(single);
    expect(
      screen.queryByRole("combobox", { name: i18n.t("cs2bench:full.filters.resolution") }),
    ).not.toBeInTheDocument();
    expect(screen.queryByRole("combobox", { name: i18n.t("cs2bench:full.filters.aspect") })).not.toBeInTheDocument();
    first.unmount();

    // Multiple resolutions (1920x1080, 1280x960, 1024x768) and aspects (4:3, 16:9).
    const { user } = await openReport(sixRounds);

    // Filter aspect = 4:3 -> rounds 1, 2, 3, 4 (numbering preserved!).
    await user.click(aspectFilter());
    await user.click(await screen.findByRole("option", { name: "4:3" }));
    expect(roundRow(1, "normal")).toBeVisible();
    expect(roundRow(4, "light")).toBeVisible();
    expect(screen.queryByRole("button", { name: (n) => n.startsWith(roundName(5, "heavy")) })).not.toBeInTheDocument();
    // Verdict stays intact.
    expect(screen.getByRole("heading", { name: i18n.t("cs2bench:full.verdict.cpu.title") })).toBeVisible();

    // Combine with sorting by Average descending -> rounds 4, 3, 2, 1.
    await user.click(sortButton(i18n.t("cs2bench:full.columns.average")));
    expect(visibleRoundNumbers()).toEqual([4, 3, 2, 1]);

    // Impossible combination (1920x1080 + 4:3) -> short empty line.
    await user.click(resFilter());
    await user.click(await screen.findByRole("option", { name: "1920×1080" }));
    expect(screen.getByText(i18n.t("cs2bench:full.filters.empty"))).toBeVisible();
  });

  it("labels unavailable numeric, memory, per-thread and screen readings", async () => {
    const { user } = await openReport(
      makeReport({
        stages: [{ stage: "normal", fps, rounds: [makeRound({ screen: null, settings: [], samples: 20 })] }],
      }),
    );
    const unavailable = i18n.t("cs2bench:full.unavailable");
    expect(roundRow(1, "normal")).toHaveTextContent(unavailable);
    await user.click(roundRow(1, "normal"));
    await user.click(section("config"));
    expect(valueOf(i18n.t("cs2bench:screen.resolution"))).toHaveTextContent(unavailable);
    await user.click(section("readings"));

    for (const key of ["gpu", "ram", "threads"] as const) {
      const value = valueOf(i18n.t(`cs2bench:full.numbers.${key}`));
      expect(value).toHaveTextContent(unavailable);
      expect(value).toBeVisible();
    }
    expect(screen.getByText(`${unavailable} / ${unavailable}`)).toBeVisible();
  });

  it("shows plan-wide round progress, adjusts for extra rounds, and cancels through its own command", async () => {
    let stop!: (error: unknown) => void;
    const tauri = mockTauri({
      cs2bench_full_run: () => new Promise((_, reject) => (stop = reject)),
      cs2bench_full_cancel: () => stop({ kind: "cancelled", message: "Stopped" }),
    });
    const { user } = renderWithProviders(
      <>
        <FullBenchButton videoTarget="account" disabled={false} rounds={2} plan={cs2FullPlan()} />
        <FullBenchPanel restorePending={false} rounds={2} />
      </>,
      { language },
    );
    await user.click(fullButton());
    await user.click(within(dialog()).getByRole("button", { name: i18n.t("cs2bench:full.confirm") }));
    await waitFor(() => expect(tauri.callsTo("cs2bench_full_run")).toHaveLength(1));
    const bar = screen.getByRole("progressbar", { name: i18n.t("cs2bench:full.button") });
    const shared = () => [...useOperationProgress.getState().active.values()][0];
    expect(bar).not.toHaveAttribute("aria-valuenow");
    expect(shared()?.label).toBe("cs2FullBench");
    expect(operationPercent(shared()?.update)).toBeNull();

    await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
      stage: "light",
      round: 3,
      totalRounds: 6,
      phase: "benchmarking",
      elapsedSeconds: 360,
      needsFocus: true,
    });
    const beforeExtra = (2 / 6) * 100;
    expect(bar).toHaveAttribute("aria-valuenow", String(beforeExtra));
    expect(operationPercent(shared()?.update)).toBe(beforeExtra);
    expect(screen.getByText(i18n.t("cs2bench:running.needsFocus"))).toBeInTheDocument();
    expect(
      screen.getByText(
        i18n.t("cs2bench:full.round", {
          stage: i18n.t("cs2bench:full.stage.light"),
          round: "3",
          total: "6",
        }),
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(i18n.t("cs2bench:full.remaining", { time: formatDuration(720_000) }), { exact: false }),
    ).toBeInTheDocument();

    // Repeated or extra round raises totalRounds before the round count moves: bar never goes backwards.
    await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
      stage: "light",
      round: 3,
      totalRounds: 7,
      phase: "benchmarking",
      elapsedSeconds: 360,
      needsFocus: true,
    });
    expect(bar).toHaveAttribute("aria-valuenow", String(beforeExtra));
    expect(operationPercent(shared()?.update)).toBe(beforeExtra);

    // Extra round increments totalRounds 6 -> 7, adding 3 min to remaining time (720 s -> 900 s).
    await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
      stage: "light",
      round: 4,
      totalRounds: 7,
      phase: "benchmarking",
      elapsedSeconds: 360,
      needsFocus: false,
    });
    const afterExtra = (3 / 7) * 100;
    expect(bar).toHaveAttribute("aria-valuenow", String(afterExtra));
    expect(operationPercent(shared()?.update)).toBe(afterExtra);
    expect(screen.queryByText(i18n.t("cs2bench:running.needsFocus"))).not.toBeInTheDocument();
    expect(
      screen.getByText(
        i18n.t("cs2bench:full.round", {
          stage: i18n.t("cs2bench:full.stage.light"),
          round: "4",
          total: "7",
        }),
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(i18n.t("cs2bench:full.remaining", { time: formatDuration(900_000) }), { exact: false }),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect((await screen.findAllByText(i18n.t("cs2bench:full.cancelled"))).length).toBeGreaterThan(0);
    expect(useOperationProgress.getState().active.size).toBe(0);
    expect(tauri.callsTo("cs2bench_full_cancel")).toHaveLength(1);
    expect(tauri.callsTo("cs2bench_cancel")).toEqual([]);
  });

  it("reports shared progress in the sidebar while on the CS2 video tab and clears it on success", async () => {
    vi.useFakeTimers();
    try {
      let finish!: (report: Cs2FullBenchReport) => void;
      let resolveStarted!: () => void;
      const started = new Promise<void>((resolve) => {
        resolveStarted = resolve;
      });
      const tauri = mockTauri({
        cs2bench_full_run: () => {
          resolveStarted();
          return new Promise<Cs2FullBenchReport>((resolve) => (finish = resolve));
        },
        cs2bench_full_labels: labels,
      });
      useNavigation.getState().goTo({ page: "cs2", tab: "video" });
      renderWithProviders(
        <>
          <SidebarOperationProgress />
          <FullBenchPanel restorePending={false} rounds={2} />
        </>,
        { language, sidebar: true },
      );

      await act(async () => {
        useCs2FullBench.getState().run("account");
        await started;
      });

      const [operation] = [...useOperationProgress.getState().active.values()];
      expect(operation).toMatchObject({
        label: "cs2FullBench",
        destination: { page: "cs2", tab: "video" },
      });
      expect(operationPercent(operation?.update)).toBeNull();

      act(() => vi.advanceTimersByTime(1_000));
      const sidebarName = i18n.t("common:progress.operations.cs2FullBench");
      const sidebarBar = screen.getByRole("progressbar", { name: sidebarName });
      const panelBar = screen.getByRole("progressbar", { name: i18n.t("cs2bench:full.button") });
      expect(sidebarBar).not.toHaveAttribute("aria-valuenow");
      expect(panelBar).not.toHaveAttribute("aria-valuenow");

      await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
        stage: "light",
        round: 3,
        totalRounds: 6,
        phase: "benchmarking",
        elapsedSeconds: 360,
        needsFocus: false,
      });
      const atRound3 = String((2 / 6) * 100);
      expect(sidebarBar).toHaveAttribute("aria-valuenow", atRound3);
      expect(panelBar).toHaveAttribute("aria-valuenow", atRound3);

      // Extra round raises totalRounds: neither bar goes backwards.
      await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
        stage: "light",
        round: 3,
        totalRounds: 7,
        phase: "benchmarking",
        elapsedSeconds: 360,
        needsFocus: false,
      });
      expect(sidebarBar).toHaveAttribute("aria-valuenow", atRound3);
      expect(panelBar).toHaveAttribute("aria-valuenow", atRound3);

      // Unknown round count becomes a moving bar.
      await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
        stage: "light",
        round: 0,
        totalRounds: 0,
        phase: "preparing",
        elapsedSeconds: 360,
        needsFocus: false,
      });
      expect(sidebarBar).not.toHaveAttribute("aria-valuenow");
      expect(panelBar).not.toHaveAttribute("aria-valuenow");

      await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
        stage: "light",
        round: 4,
        totalRounds: 7,
        phase: "benchmarking",
        elapsedSeconds: 420,
        needsFocus: false,
      });
      const atRound4 = String((3 / 7) * 100);
      expect(sidebarBar).toHaveAttribute("aria-valuenow", atRound4);
      expect(panelBar).toHaveAttribute("aria-valuenow", atRound4);

      const finished = new Promise<void>((resolve) => {
        const unsubscribe = useCs2FullBench.subscribe((state) => {
          if (state.running) return;
          unsubscribe();
          resolve();
        });
      });
      await act(async () => {
        finish(makeReport());
        await finished;
      });
      expect(useOperationProgress.getState().active.size).toBe(0);
      expect(screen.queryByRole("progressbar", { name: sidebarName })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("offers recovery on reopening without starting a run", async () => {
    const tauri = mockTauri({ cs2bench_full_restore: undefined });
    const { user } = renderWithProviders(<FullBenchPanel restorePending rounds={2} />, { language });
    expect(screen.getByText(i18n.t("cs2bench:full.restorePending"))).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:full.restore") }));
    expect((await screen.findAllByText(i18n.t("cs2bench:full.restored"))).length).toBeGreaterThan(0);
    expect(tauri.callsTo("cs2bench_full_restore")).toHaveLength(1);
    expect(tauri.callsTo("cs2bench_full_run")).toEqual([]);
  });

  it("cancels the complete benchmark and waits for cleanup before closing the window", async () => {
    let stop!: (error: unknown) => void;
    const tauri = mockTauri({
      cs2bench_full_run: () => new Promise((_, reject) => (stop = reject)),
      cs2bench_full_cancel: undefined,
      "plugin:window|destroy": undefined,
    });
    const { user } = renderWithProviders(<Cs2CloseGuard />, { language });
    act(() => useCs2FullBench.getState().run("account"));
    await waitFor(() => expect(tauri.callsTo("cs2bench_full_run")).toHaveLength(1));
    await tauri.emit(CS2BENCH_FULL_PROGRESS_EVENT, {
      stage: "heavy",
      round: 5,
      totalRounds: 6,
      phase: "benchmarking",
      elapsedSeconds: 720,
      needsFocus: false,
    });

    await tauri.emit("tauri://close-requested", undefined);
    const closeDialog = within(await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:close.title") }));
    expect(closeDialog.getByText(i18n.t("cs2bench:full.closeBody"))).toBeVisible();
    expect(tauri.callsTo("cs2bench_full_cancel")).toHaveLength(0);
    expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(0);
    await user.click(closeDialog.getByRole("button", { name: i18n.t("cs2bench:close.confirm") }));
    expect(tauri.callsTo("cs2bench_full_cancel")).toHaveLength(1);
    expect(tauri.callsTo("cs2bench_cancel")).toHaveLength(0);
    expect(closeDialog.getByText(i18n.t("cs2bench:full.closing"))).toBeVisible();
    expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(0);

    stop({ kind: "cancelled", message: "Stopped" });
    await waitFor(() => expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(1));
  });
});

describe("useCs2FullBench shared progress", () => {
  it("clears shared progress after failure and early cancel", async () => {
    const tauri = mockTauri({
      cs2bench_full_run: () => Promise.reject({ kind: "failed", message: "CS2 did not open." }),
    });
    act(() => useCs2FullBench.getState().run("account"));
    await waitFor(() => expect(useCs2FullBench.getState().running).toBe(false));
    expect(useOperationProgress.getState().active.size).toBe(0);

    // Cancelled before the event listener resolves: finishes without launching the backend command.
    tauri.clearCalls();
    act(() => useCs2FullBench.getState().run("account"));
    expect(useOperationProgress.getState().active.size).toBe(1);
    await act(() => useCs2FullBench.getState().cancelAndWait());
    expect(useOperationProgress.getState().active.size).toBe(0);
    expect(tauri.callsTo("cs2bench_full_run")).toEqual([]);
  });

  it("clears shared progress when subscribing to progress events fails", async () => {
    mockIPC(() => Promise.reject("listen failed"));
    act(() => useCs2FullBench.getState().run("account"));
    await waitFor(() => expect(useCs2FullBench.getState().running).toBe(false));
    expect(useOperationProgress.getState().active.size).toBe(0);
  });

  it("calculates full benchmark percentage and never goes backwards", () => {
    const event = (round: number, totalRounds: number) => ({
      stage: "normal" as const,
      round,
      totalRounds,
      phase: "benchmarking" as const,
      elapsedSeconds: 30,
      needsFocus: false,
    });
    expect(cs2FullBenchPercent(null)).toBeNull();
    expect(cs2FullBenchPercent(event(0, 6))).toBeNull();
    expect(cs2FullBenchPercent(event(1, 0))).toBeNull();
    expect(cs2FullBenchPercent(event(1, 6))).toBe(0);
    expect(cs2FullBenchPercent(event(3, 6))).toBe((2 / 6) * 100);
    expect(cs2FullBenchPercent(event(3, 7), (2 / 6) * 100)).toBe((2 / 6) * 100);
    expect(cs2FullBenchPercent(event(4, 7), (2 / 6) * 100)).toBe((3 / 7) * 100);
  });
});
