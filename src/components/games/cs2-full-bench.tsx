import { type ReactNode, useEffect, useId, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { ArrowDown, ArrowUp, ArrowUpDown, ChevronRight } from "lucide-react";
import { toast } from "@/lib/toast";

import { CollapsibleHeader } from "@/components/layout/collapsible-header";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { InfoPopover } from "@/components/layout/info-popover";
import { StatusMessage } from "@/components/layout/status-message";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { OperationTrack } from "@/components/layout/operation-progress";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { api } from "@/lib/api";
import { estimateMinutes, formatDelta, formatFps, fullBenchPartialText, fullBenchSummary } from "@/lib/cs2bench";
import { errorMessage, formatBytes, formatDuration, formatHz, formatNumber, formatUnixDateTime } from "@/lib/format";
import { invalidate } from "@/lib/queries";
import {
  CS2BENCH_FULL_LEVELS,
  CS2BENCH_FULL_RESTORED_EVENT,
  type Cs2BenchStatus,
  type Cs2FullBenchCrossover,
  type Cs2FullBenchLevel,
  type Cs2FullBenchMonitorAssessment,
  type Cs2FullBenchPlan,
  type Cs2FullBenchReport,
  type Cs2FullBenchRound,
  type Cs2FullBenchSettingImpact,
  type Cs2FullBenchSettingLabel,
  type Cs2FullBenchStage,
  type Cs2RoundVideoRequest,
  type Cs2Screen,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { useCs2BenchNotices } from "@/stores/cs2-bench-notice";
import { useCs2FullBench } from "@/stores/cs2-full-bench";

const EMPTY_VALUE = "–";
const CORE_STAGES_COUNT = 3;

const KNOWN_ASPECTS: readonly { label: string; ratio: number; tolerance: number }[] = [
  { label: "4:3", ratio: 4 / 3, tolerance: 0.02 },
  { label: "5:4", ratio: 5 / 4, tolerance: 0.02 },
  { label: "16:10", ratio: 16 / 10, tolerance: 0.02 },
  { label: "16:9", ratio: 16 / 9, tolerance: 0.02 },
  { label: "21:9", ratio: 21 / 9, tolerance: 0.03 },
  { label: "32:9", ratio: 32 / 9, tolerance: 0.02 },
];

function aspectLabel(width: number, height: number): string | null {
  if (width <= 0 || height <= 0) return null;
  const ratio = width / height;
  const match = KNOWN_ASPECTS.find((a) => Math.abs(ratio - a.ratio) / a.ratio <= a.tolerance);
  return match ? match.label : null;
}

function LevelOption({ value, title, hint }: { value: Cs2FullBenchLevel; title: string; hint: string }) {
  const id = useId();
  return (
    <label
      htmlFor={id}
      className="flex cursor-pointer items-start gap-3 rounded-lg border p-3 text-left text-sm hover:bg-muted/40 has-data-checked:border-primary"
    >
      <RadioGroupItem id={id} value={value} aria-labelledby={`${id}-title`} aria-describedby={`${id}-hint`} />
      <span className="min-w-0">
        <span id={`${id}-title`} className="block font-medium">
          {title}
        </span>
        <span id={`${id}-hint`} className="block text-muted-foreground">
          {hint}
        </span>
      </span>
    </label>
  );
}

export function FullBenchButton({
  videoTarget,
  disabled,
  rounds,
  plan = null,
}: {
  videoTarget: string | null;
  disabled: boolean;
  rounds: number;
  plan?: Cs2FullBenchPlan | null;
}) {
  const { t } = useTranslation(["cs2bench", "common"]);
  const [open, setOpen] = useState(false);
  const [level, setLevel] = useState<Cs2FullBenchLevel>("quick");
  const run = useCs2FullBench((s) => s.run);

  const selectedPlan = plan?.[level] ?? null;
  const selectedMinutes = selectedPlan ? estimateMinutes(selectedPlan.rounds)[0] : null;

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) setLevel("quick");
      }}
    >
      <DialogTrigger asChild>
        <Button variant="outline" disabled={disabled || !videoTarget}>
          {t("full.button")}
        </Button>
      </DialogTrigger>
      <DialogContent className="sm:max-w-md" showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>{t("full.button")}</DialogTitle>
          <DialogDescription>
            {selectedMinutes !== null
              ? t("full.intro", { minutes: formatNumber(selectedMinutes) })
              : t("full.introUnknown")}
          </DialogDescription>
        </DialogHeader>
        <RadioGroup
          value={level}
          onValueChange={(value) => setLevel(value as Cs2FullBenchLevel)}
          aria-label={t("full.levelLabel")}
        >
          {CS2BENCH_FULL_LEVELS.map((id) => {
            const levelPlan = plan?.[id];
            const hint = levelPlan
              ? t(`full.level.${id}.description`, {
                  rounds: formatNumber(levelPlan.rounds),
                  minutes: formatNumber(estimateMinutes(levelPlan.rounds)[0]),
                })
              : t(`full.level.${id}.short`);
            return <LevelOption key={id} value={id} title={t(`full.level.${id}.title`)} hint={hint} />;
          })}
        </RadioGroup>
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="outline">{t("common:actions.cancel")}</Button>
          </DialogClose>
          <Button
            disabled={disabled || !videoTarget}
            onClick={() => {
              if (!videoTarget || disabled) return;
              setOpen(false);
              run(videoTarget, level, selectedPlan?.rounds ?? rounds * CORE_STAGES_COUNT);
            }}
          >
            {t("full.confirm")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function RoundReadings({ data }: { data: Cs2FullBenchRound }) {
  const { t } = useTranslation("cs2bench");
  const m = data.reading;
  const number = (value: number | null) =>
    value === null ? t("full.unavailable") : formatNumber(Math.round(value * 10) / 10);
  const bytes = (value: number | null) => (value === null ? t("full.unavailable") : formatBytes(value));
  const rows = [
    [t("result.avgFps"), formatFps(data.fps.avgFps)],
    [t("result.p1"), formatFps(data.fps.p1Fps)],
    [t("full.numbers.gpu"), number(m.gpuPercent)],
    [t("full.numbers.temperature"), number(m.gpuTemperature)],
    [t("full.numbers.hotspot"), number(m.gpuHotspot)],
    [t("full.numbers.clock"), number(m.gpuClock)],
    [t("full.numbers.power"), number(m.gpuPower)],
    [t("full.numbers.vram"), `${bytes(m.vramUsedBytes)} / ${bytes(m.vramTotalBytes)}`],
    [t("full.numbers.cpu"), number(m.cpuPercent)],
    [t("full.numbers.threads"), m.cpuThreads.length ? m.cpuThreads.map(number).join(" · ") : t("full.unavailable")],
    [t("full.numbers.ram"), bytes(m.ramFree)],
    [t("full.numbers.committed"), bytes(m.committed)],
    [t("full.numbers.pages"), number(m.pageReads)],
    [t("full.numbers.samples"), number(data.samples)],
  ];

  return <Values rows={rows} />;
}

function Values({ rows }: { rows: string[][] }) {
  return (
    <dl className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] gap-x-2 gap-y-1">
      {rows.map(([label, value]) => (
        <div key={label} className="contents">
          <dt className="text-muted-foreground">{label}</dt>
          <dd className="text-right tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function screenRows(screen: Cs2Screen | null, t: TFunction<"cs2bench">) {
  const unavailable = t("full.unavailable");
  const aspect = screen && (["0", "1", "2"] as const)[screen.aspect];
  const [numerator, denominator] = screen?.refreshRate?.value.split("/").map(Number) ?? [];
  const hz = numerator / denominator;
  return [
    [t("screen.displayMode"), screen ? t(`screen.mode.${screen.displayMode}`) : unavailable],
    [t("screen.aspectRatio"), aspect ? t(`screen.aspect.${aspect}`) : unavailable],
    [t("screen.resolution"), screen ? `${screen.width}×${screen.height}` : unavailable],
    [
      t("screen.refreshRate"),
      !screen
        ? unavailable
        : !screen.refreshRate
          ? t("screen.systemRate")
          : Number.isFinite(hz)
            ? formatHz(hz)
            : unavailable,
    ],
  ];
}

function RoundSettings({ data, settings }: { data: Cs2FullBenchRound; settings: Cs2FullBenchSettingLabel[] }) {
  const { t } = useTranslation("cs2bench");
  return (
    <Values
      rows={[...screenRows(data.screen, t), ...settings.map((s) => [s.label, s.value ?? t("full.unavailable")])]}
    />
  );
}

interface RoundApplication {
  status: Cs2BenchStatus;
  disabled: boolean;
  apply: (request: Cs2RoundVideoRequest) => void;
}

function hasRoundConfiguration(data: Cs2FullBenchRound) {
  return (
    data.screen &&
    (data.screen.displayMode !== "fullscreen" || data.screen.refreshRate?.value) &&
    data.settings.length > 0 &&
    data.settings.every(({ value }) => typeof value === "string")
  );
}

function RoundApplyButton({
  data,
  labels,
  application,
  className,
}: {
  data: Cs2FullBenchRound;
  labels: Cs2FullBenchSettingLabel[];
  application?: RoundApplication;
  className?: string;
}) {
  const { t } = useTranslation("cs2bench");
  const { t: common } = useTranslation("common");
  const [confirmTarget, setConfirmTarget] = useState<string | null>(null);
  if (!application || !data.screen || !hasRoundConfiguration(data)) return null;
  const { status, disabled, apply } = application;
  const { displayMode, width, height, aspect, refreshRate } = data.screen;
  const { screen: current, videoTarget } = status;
  const unavailable = t("full.unavailable");
  const inUse =
    current !== null &&
    current.displayMode === displayMode &&
    current.width === width &&
    current.height === height &&
    current.aspect === aspect &&
    current.refreshRate?.value === refreshRate?.value &&
    data.settings.every(({ key, value }) =>
      status.videoSettings.some((setting) => setting.key === key && setting.value === value),
    );
  const blocked = disabled || !videoTarget || !current || inUse;
  const currentRows = screenRows(current, t);
  const rows = screenRows(data.screen, t).flatMap(([label, next], index) => {
    const previous = currentRows[index][1];
    if (index === 3 && previous === next && current?.refreshRate?.value !== refreshRate?.value) {
      return [[label, `${previous} (${current?.refreshRate?.value}) → ${next} (${refreshRate?.value})`]];
    }
    return previous === next ? [] : [[label, `${previous} → ${next}`]];
  });
  for (const { key, value } of data.settings) {
    const previous = status.videoSettings.find((setting) => setting.key === key)?.value ?? null;
    if (previous === value) continue;
    const profileSetting = status.profiles
      .flatMap((profile) => profile.settings)
      .find((setting) => setting.key === key);
    const wanted = labels.find((label) => label.key === key);
    rows.push([
      wanted?.label ?? profileSetting?.label ?? key,
      `${previous === null ? unavailable : (profileSetting?.currentValueLabel ?? previous)} → ${wanted?.value ?? value}`,
    ]);
  }

  const heightChanges = current !== null && current.height > 0 && height > 0 && height !== current.height;
  const applyLabel = common("actions.apply");
  return (
    <ConfirmDialog
      open={confirmTarget !== null}
      onOpenChange={(open) => setConfirmTarget(open ? videoTarget : null)}
      trigger={
        <Button size="sm" disabled={blocked} className={className}>
          {inUse ? t("full.inUse") : applyLabel}
        </Button>
      }
      title={t("full.applyTitle")}
      confirmLabel={applyLabel}
      disabled={blocked || videoTarget !== confirmTarget}
      className="max-h-[85vh] overflow-y-auto sm:max-w-lg!"
      onConfirm={() => {
        if (blocked || !confirmTarget || confirmTarget !== videoTarget) return;
        apply({
          videoTarget: confirmTarget,
          round: {
            screen: { displayMode, width, height, aspect, refreshRate: refreshRate?.value ?? "0/0" },
            settings: data.settings,
          },
        });
      }}
    >
      <Values rows={rows} />
      {heightChanges ? <StatusMessage tone="warning">{t("screen.crosshairWarning")}</StatusMessage> : null}
    </ConfirmDialog>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <Collapsible>
      <CollapsibleHeader className="px-2">{title}</CollapsibleHeader>
      <CollapsibleContent className="px-2 pt-1 pb-2">{children}</CollapsibleContent>
    </Collapsible>
  );
}

type SortColumn = "resolution" | "average" | "max" | "min";
type SortDirection = "desc" | "asc";
interface SortState {
  column: SortColumn;
  direction: SortDirection;
}

interface IndexedRound {
  index: number;
  stage: Cs2FullBenchStage;
  data: Cs2FullBenchRound;
  resKey: string | null;
  pixels: number | null;
  aspect: string | null;
}

function sortValue(item: IndexedRound, column: SortColumn): number | null {
  switch (column) {
    case "resolution":
      return item.pixels;
    case "average":
      return Number.isFinite(item.data.fps.avgFps) ? item.data.fps.avgFps : null;
    case "max":
      return item.data.maxFps;
    case "min":
      return item.data.minFps;
  }
}

function sortRounds(items: readonly IndexedRound[], sort: SortState | null): IndexedRound[] {
  if (!sort) return [...items];
  return [...items].sort((a, b) => {
    const va = sortValue(a, sort.column);
    const vb = sortValue(b, sort.column);
    if (va === null && vb === null) return a.index - b.index;
    if (va === null) return 1;
    if (vb === null) return -1;
    if (va !== vb) return sort.direction === "desc" ? vb - va : va - vb;
    return a.index - b.index;
  });
}

function nextSort(current: SortState | null, column: SortColumn): SortState | null {
  if (current?.column !== column) return { column, direction: "desc" };
  if (current.direction === "desc") return { column, direction: "asc" };
  return null;
}

function SortHeader({
  column,
  label,
  sort,
  onToggle,
  align = "left",
  className,
}: {
  column: SortColumn;
  label: string;
  sort: SortState | null;
  onToggle: (column: SortColumn) => void;
  align?: "left" | "right";
  className?: string;
}) {
  const active = sort?.column === column ? sort.direction : null;
  const ariaSort = active === "desc" ? "descending" : active === "asc" ? "ascending" : "none";
  return (
    <div role="columnheader" aria-sort={ariaSort} className={cn(align === "right" && "flex justify-end", className)}>
      <button
        type="button"
        onClick={() => onToggle(column)}
        className={cn(
          "inline-flex items-center gap-1 rounded py-1 text-sm font-medium outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring",
          active && "text-foreground",
        )}
      >
        <span>{label}</span>
        {active === "desc" ? (
          <ArrowDown aria-hidden="true" className="size-3.5 shrink-0" />
        ) : active === "asc" ? (
          <ArrowUp aria-hidden="true" className="size-3.5 shrink-0" />
        ) : (
          <ArrowUpDown aria-hidden="true" className="size-3.5 shrink-0 opacity-50" />
        )}
      </button>
    </div>
  );
}

// A linha da rodada tem colunas e a seta à esquerda, por isso não usa o `CollapsibleHeader`.
const ROW =
  "group flex min-h-12 w-full items-center gap-2 rounded-md px-2 py-2 text-left outline-none hover:bg-muted/40 focus-visible:ring-3 focus-visible:ring-ring";
const COLUMNS =
  "grid min-w-0 flex-1 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-0.5 @min-[36rem]:grid-cols-[minmax(0,1fr)_9rem_15rem] @min-[36rem]:gap-x-5";
const RESOLUTION_COL = "col-start-1 row-start-2 @min-[36rem]:col-start-2 @min-[36rem]:row-start-1";
const METRICS_COLUMNS =
  "col-start-2 row-start-1 row-span-2 grid w-[15rem] grid-cols-3 items-center gap-x-3 text-right tabular-nums @min-[36rem]:col-start-3 @min-[36rem]:row-span-1";

function formatResolutionCell(screen: Cs2Screen | null, aspect: string | null, unavailable: string): string {
  if (!screen) return unavailable;
  const base = `${screen.width}×${screen.height}`;
  return aspect ? `${base} · ${aspect}` : base;
}

function RoundList({
  report,
  labels,
  application,
}: {
  report: Cs2FullBenchReport;
  labels: Cs2FullBenchSettingLabel[][] | undefined;
  application?: RoundApplication;
}) {
  const { t } = useTranslation("cs2bench");
  const titleId = useId();
  const viewport = useRef<HTMLDivElement>(null);
  const resFilterId = useId();
  const aspectFilterId = useId();
  const [resolutionFilter, setResolutionFilter] = useState("all");
  const [aspectFilter, setAspectFilter] = useState("all");
  const [sort, setSort] = useState<SortState | null>(null);

  const indexedRounds = useMemo<IndexedRound[]>(
    () =>
      report.stages
        .flatMap((s) => s.rounds.map((data) => ({ stage: s.stage, data })))
        .map((item, index) => {
          const s = item.data.screen;
          return {
            ...item,
            index,
            resKey: s ? `${s.width}×${s.height}` : null,
            pixels: s ? s.width * s.height : null,
            aspect: s ? aspectLabel(s.width, s.height) : null,
          };
        }),
    [report.stages],
  );

  const resolutionOptions = useMemo(() => {
    const seen = new Map<string, number>();
    for (const r of indexedRounds) {
      if (r.resKey !== null && r.pixels !== null && !seen.has(r.resKey)) {
        seen.set(r.resKey, r.pixels);
      }
    }
    return [...seen.entries()].sort((a, b) => b[1] - a[1]).map(([key]) => key);
  }, [indexedRounds]);

  const aspectOptions = useMemo(() => {
    const present = new Set<string>();
    for (const r of indexedRounds) {
      if (r.aspect !== null) present.add(r.aspect);
    }
    return KNOWN_ASPECTS.map((a) => a.label).filter((label) => present.has(label));
  }, [indexedRounds]);

  const activeResolution = resolutionOptions.includes(resolutionFilter) ? resolutionFilter : "all";
  const activeAspect = aspectOptions.includes(aspectFilter) ? aspectFilter : "all";

  const visibleRounds = useMemo(() => {
    const filtered = indexedRounds.filter(
      (r) =>
        (activeResolution === "all" || r.resKey === activeResolution) &&
        (activeAspect === "all" || r.aspect === activeAspect),
    );
    return sortRounds(filtered, sort);
  }, [indexedRounds, activeResolution, activeAspect, sort]);

  const resetScroll = () => {
    if (viewport.current) viewport.current.scrollTop = 0;
  };
  const toggleSort = (column: SortColumn) => {
    resetScroll();
    setSort((current) => nextSort(current, column));
  };
  const showResolutionFilter = resolutionOptions.length > 1;
  const showAspectFilter = aspectOptions.length > 1;

  return (
    <div className="@container space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5">
          <h4 id={titleId} className="font-medium text-foreground">
            {t("full.roundsTitle")}
          </h4>
          <InfoPopover label={t("full.samplingInfo")}>
            <p>{t("full.samplingMissing")}</p>
          </InfoPopover>
        </div>
        {(showResolutionFilter || showAspectFilter) && (
          <div className="flex flex-wrap items-center gap-3">
            {showResolutionFilter && (
              <div className="flex items-center gap-2">
                <label htmlFor={resFilterId} className="text-muted-foreground">
                  {t("full.filters.resolution")}
                </label>
                <Select
                  value={activeResolution}
                  onValueChange={(value) => {
                    resetScroll();
                    setResolutionFilter(value);
                  }}
                >
                  <SelectTrigger id={resFilterId} className="w-36">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent position="popper">
                    <SelectItem value="all">{t("full.filters.all")}</SelectItem>
                    {resolutionOptions.map((res) => (
                      <SelectItem key={res} value={res}>
                        {res}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            )}
            {showAspectFilter && (
              <div className="flex items-center gap-2">
                <label htmlFor={aspectFilterId} className="text-muted-foreground">
                  {t("full.filters.aspect")}
                </label>
                <Select
                  value={activeAspect}
                  onValueChange={(value) => {
                    resetScroll();
                    setAspectFilter(value);
                  }}
                >
                  <SelectTrigger id={aspectFilterId} className="w-28">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent position="popper">
                    <SelectItem value="all">{t("full.filters.all")}</SelectItem>
                    {aspectOptions.map((aspect) => (
                      <SelectItem key={aspect} value={aspect}>
                        {aspect}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            )}
          </div>
        )}
      </div>

      <div>
        <div className="border-b pr-2.5">
          <div role="row" className="flex items-center gap-2 px-2 pb-1 text-muted-foreground">
            <span className="size-5 shrink-0" aria-hidden="true" />
            <div className={COLUMNS}>
              <div role="columnheader" className="text-sm font-medium">
                {t("full.columns.round")}
              </div>
              <SortHeader
                column="resolution"
                label={t("screen.resolution")}
                sort={sort}
                onToggle={toggleSort}
                className={RESOLUTION_COL}
              />
              <div className={METRICS_COLUMNS}>
                <SortHeader
                  column="average"
                  label={t("full.columns.average")}
                  sort={sort}
                  onToggle={toggleSort}
                  align="right"
                />
                <SortHeader
                  column="max"
                  label={t("full.columns.max")}
                  sort={sort}
                  onToggle={toggleSort}
                  align="right"
                />
                <SortHeader
                  column="min"
                  label={t("full.columns.min")}
                  sort={sort}
                  onToggle={toggleSort}
                  align="right"
                />
              </div>
            </div>
          </div>
        </div>

        <ScrollArea
          type="scroll"
          viewportProps={{
            ref: viewport,
            role: "region",
            "aria-labelledby": titleId,
            tabIndex: 0,
            // `relative` prende os textos sr-only aqui: sem ele, eles esticam o cartão além da lista.
            className: "relative max-h-[max(10rem,45vh)] pr-2.5 [&>div]:block!",
          }}
        >
          {indexedRounds.length > 0 && visibleRounds.length === 0 ? (
            <p className="border-b px-2 py-4 text-muted-foreground">{t("full.filters.empty")}</p>
          ) : (
            visibleRounds.map((item) => {
              const { stage, data, index, aspect } = item;
              return (
                <Collapsible key={index} className="border-b">
                  <CollapsibleTrigger className={ROW}>
                    <ChevronRight
                      aria-hidden="true"
                      className="size-5 shrink-0 text-muted-foreground transition-transform duration-200 group-data-[state=open]:rotate-90"
                    />
                    <span className={COLUMNS}>
                      <span className="flex flex-wrap items-center gap-1.5 font-medium break-words">
                        <span>
                          {t("full.roundName", { round: formatNumber(index + 1), stage: t(`full.stage.${stage}`) })}
                        </span>
                        {data.discarded && (
                          <Badge variant="outline" className="text-xs font-normal text-muted-foreground">
                            {t("full.discarded")}
                          </Badge>
                        )}
                      </span>
                      <span
                        className={cn(
                          RESOLUTION_COL,
                          "text-muted-foreground tabular-nums @min-[36rem]:text-foreground",
                        )}
                      >
                        <span className="sr-only">{t("screen.resolution")} </span>
                        {formatResolutionCell(data.screen, aspect, t("full.unavailable"))}
                      </span>
                      <span className={METRICS_COLUMNS}>
                        <span>
                          <span className="sr-only">{t("full.columns.average")} </span>
                          {formatFps(data.fps.avgFps)}
                        </span>
                        <span className={cn(data.maxFps === null && "text-muted-foreground")}>
                          <span className="sr-only">{t("full.columns.max")} </span>
                          {data.maxFps !== null ? formatFps(data.maxFps) : EMPTY_VALUE}
                        </span>
                        <span className={cn(data.minFps === null && "text-muted-foreground")}>
                          <span className="sr-only">{t("full.columns.min")} </span>
                          {data.minFps !== null ? formatFps(data.minFps) : EMPTY_VALUE}
                        </span>
                      </span>
                    </span>
                  </CollapsibleTrigger>
                  <CollapsibleContent className="pb-2 pl-7">
                    <Section title={t("full.config")}>
                      <RoundSettings data={data} settings={labels?.[index] ?? []} />
                      <RoundApplyButton
                        data={data}
                        labels={labels?.[index] ?? []}
                        application={application}
                        className="mt-2"
                      />
                    </Section>
                    <Section title={t("full.readings")}>
                      <RoundReadings data={data} />
                    </Section>
                  </CollapsibleContent>
                </Collapsible>
              );
            })
          )}
        </ScrollArea>
      </div>
    </div>
  );
}

function deltaTone(delta: number | null): string {
  if (delta === null) return "text-muted-foreground";
  if (delta > 0.5) return "font-medium text-success";
  if (delta < -0.5) return "font-medium text-destructive";
  return "text-muted-foreground";
}

function CrossoverBlock({ crossover }: { crossover: Cs2FullBenchCrossover }) {
  const { t } = useTranslation("cs2bench");
  if (!crossover.resolutionTested && !crossover.graphicsTested) return null;
  const rows: { key: string; label: string; delta: number | null }[] = [];
  if (crossover.resolutionTested) {
    rows.push({
      key: "resolution",
      label: t("full.crossover.resolution"),
      delta: crossover.resolutionDeltaPct,
    });
  }
  if (crossover.graphicsTested) {
    rows.push({
      key: "graphics",
      label: t("full.crossover.graphics"),
      delta: crossover.graphicsDeltaPct,
    });
  }
  return (
    <div className="space-y-1.5 border-t pt-3">
      <h4 className="font-medium text-foreground">{t("full.crossover.title")}</h4>
      <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 gap-y-1">
        {rows.map((row) => (
          <div key={row.key} className="contents">
            <dt className="text-muted-foreground">{row.label}</dt>
            <dd className={cn("text-right tabular-nums", deltaTone(row.delta))}>
              {row.delta !== null ? formatDelta(row.delta) : t("full.noClearDiff")}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

function ImpactsBlock({ impacts }: { impacts: Cs2FullBenchSettingImpact[] }) {
  const { t } = useTranslation("cs2bench");
  if (impacts.length === 0) return null;
  return (
    <div className="space-y-1.5 border-t pt-3">
      <h4 className="font-medium text-foreground">{t("full.impacts.title")}</h4>
      <div className="grid grid-cols-[minmax(0,1fr)_4.5rem_4.5rem] items-baseline gap-x-3 gap-y-1">
        <span className="text-muted-foreground">{t("full.impacts.setting")}</span>
        <span className="text-right text-muted-foreground">{t("full.columns.average")}</span>
        <span className="text-right text-muted-foreground">{t("result.p1")}</span>
        {impacts.map((item) => {
          const unclear = item.avgDeltaPct === null && item.p1DeltaPct === null;
          return (
            <div key={item.stage} className="contents">
              <span>{t(`full.setting.${item.stage}`)}</span>
              {unclear ? (
                <span className="col-span-2 text-right text-muted-foreground">{t("full.noClearDiff")}</span>
              ) : (
                <>
                  <span className={cn("text-right tabular-nums", deltaTone(item.avgDeltaPct))}>
                    {item.avgDeltaPct !== null ? formatDelta(item.avgDeltaPct) : EMPTY_VALUE}
                  </span>
                  <span className={cn("text-right tabular-nums", deltaTone(item.p1DeltaPct))}>
                    {item.p1DeltaPct !== null ? formatDelta(item.p1DeltaPct) : EMPTY_VALUE}
                  </span>
                </>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}

const target = (monitor: Cs2FullBenchMonitorAssessment) => ({
  targetAvg: formatFps(monitor.targetAvg),
  targetP1: formatFps(monitor.targetP1),
});

function FullBenchResult({ report, application }: { report: Cs2FullBenchReport; application?: RoundApplication }) {
  const { t } = useTranslation("cs2bench");
  const { conclusion, monitor } = report;
  const summary = fullBenchSummary(t, report);
  const partialNoticePending = useCs2BenchNotices((s) =>
    s.notices.some((notice) => notice.kind === "full" && notice.report === report),
  );
  const recommended = monitor?.recommendedStage
    ? report.stages.find((s) => s.stage === monitor.recommendedStage)
    : undefined;
  const rounds = useMemo(() => report.stages.flatMap((stage) => stage.rounds), [report.stages]);
  const settings = useMemo(() => rounds.map((round) => round.settings), [rounds]);
  // Os rótulos vêm do backend: a consulta é refeita quando o idioma muda.
  const { data: labels } = useQuery({
    queryKey: ["cs2bench", "fullLabels", settings],
    queryFn: () => api.cs2benchFullLabels(settings),
  });
  const recommendedRound = recommended?.rounds.find((round) => !round.discarded && hasRoundConfiguration(round));

  const verdictAction =
    conclusion === "inconsistent" && report.inconsistentStages.length > 0
      ? t("full.verdict.inconsistent.stages", {
          stages: report.inconsistentStages.map((s) => t(`full.stage.${s}`)).join(", "),
        })
      : t(`full.verdict.${conclusion}.action`);

  const monitorTitle = monitor
    ? monitor.rating === "headroom"
      ? t("full.monitor.headroom")
      : monitor.rating === "dips"
        ? t("full.monitor.dips", { hz: formatHz(monitor.hz) })
        : monitor.rating === "tight"
          ? t("full.monitor.tight", { hz: formatHz(monitor.hz) })
          : t("full.monitor.below", { hz: formatHz(monitor.hz) })
    : null;

  return (
    <section aria-label={t("full.result")} className="space-y-4 border-t px-4 py-4 text-sm">
      <div className="space-y-1.5">
        <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
          <h3 className="text-base font-semibold">{monitorTitle ?? t(`full.verdict.${conclusion}.title`)}</h3>
          {report.finishedAt > 0 && (
            <span className="text-xs text-muted-foreground tabular-nums">{formatUnixDateTime(report.finishedAt)}</span>
          )}
        </div>

        {report.partial && !partialNoticePending && (
          <StatusMessage tone="warning">{fullBenchPartialText(t, report)}</StatusMessage>
        )}

        {summary && <p className="text-muted-foreground tabular-nums">{summary}</p>}

        {monitor ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <p>
                {monitor.rating === "headroom"
                  ? t("full.monitor.keep")
                  : recommended
                    ? t("full.monitor.recommended", {
                        stage: t(`full.stage.${recommended.stage}`),
                        avg: formatFps(recommended.fps.avgFps),
                        p1: formatFps(recommended.fps.p1Fps),
                        ...target(monitor),
                      })
                    : t("full.monitor.noneMet", target(monitor))}
              </p>
              {monitor.rating !== "headroom" && recommendedRound && (
                <RoundApplyButton
                  data={recommendedRound}
                  labels={labels?.[rounds.indexOf(recommendedRound)] ?? []}
                  application={application}
                />
              )}
            </div>
            <p className="text-muted-foreground">
              <span className="font-medium text-foreground">{t(`full.verdict.${conclusion}.title`)}.</span>
              {monitor.rating !== "headroom" ? ` ${verdictAction}` : ""}
            </p>
          </>
        ) : (
          <p>{verdictAction}</p>
        )}

        {report.normalIsLight && <p>{t("full.same")}</p>}
        {report.heavyBelowGpuLimit && <p>{t("full.headroom")}</p>}
        {report.lowRam && <p>{t("full.lowRam")}</p>}
        {report.vramFull && <p>{t("full.vramFull")}</p>}
        {report.hotGpu && <p>{t("full.hotGpu")}</p>}
        {(report.lowRam === null || report.vramFull === null || report.hotGpu === null) && (
          <p className="text-muted-foreground">{t("full.missingExtras")}</p>
        )}
      </div>

      {report.crossover && <CrossoverBlock crossover={report.crossover} />}
      {report.settingImpacts.length > 0 && <ImpactsBlock impacts={report.settingImpacts} />}

      <div className="border-t pt-3">
        <RoundList report={report} labels={labels} application={application} />
      </div>
    </section>
  );
}

export function FullBenchPanel({
  rounds,
  restorePending,
  savedReport = null,
  application,
}: {
  rounds: number;
  restorePending: boolean;
  savedReport?: Cs2FullBenchReport | null;
  application?: RoundApplication;
}) {
  const { t } = useTranslation(["cs2bench", "common"]);
  const { running, cancelling, plannedRounds, progress, percent, cancel, report } = useCs2FullBench();
  const restore = useMutation({
    mutationFn: api.cs2benchFullRestore,
    onSuccess: () => toast.success(t("full.restored")),
    onError: (error) => toast.error(t("toast.stopped"), { description: errorMessage(error) }),
    onSettled: () => invalidate("cs2bench"),
  });

  useEffect(() => {
    if (!restorePending) return;
    const unsubscribe = listen(CS2BENCH_FULL_RESTORED_EVENT, () => void invalidate("cs2bench"));
    return () => {
      void unsubscribe.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [restorePending]);

  if (running) {
    const totalRounds = progress?.totalRounds ?? plannedRounds ?? rounds * CORE_STAGES_COUNT;
    const estimate = estimateMinutes(totalRounds)[0] * 60;
    const elapsed = progress?.elapsedSeconds ?? 0;
    const remaining = estimate - elapsed;
    return (
      <div className="space-y-2 border-t px-4 py-4">
        <div className="flex items-center justify-between gap-3">
          <div className="text-sm" role="status">
            <p className="font-medium">{t("full.button")}</p>
            {progress && (
              <p>
                {t("full.round", {
                  stage: t(`full.stage.${progress.stage}`),
                  round: formatNumber(progress.round),
                  total: formatNumber(progress.totalRounds),
                })}
              </p>
            )}
            <p className="text-muted-foreground">
              {t(`full.phase.${progress?.phase ?? "preparing"}`)} ·{" "}
              {remaining > 0 ? t("full.remaining", { time: formatDuration(remaining * 1000) }) : t("full.overtime")}
            </p>
            {progress?.needsFocus && <StatusMessage tone="warning">{t("running.needsFocus")}</StatusMessage>}
          </div>
          <Button variant="outline" disabled={cancelling} onClick={cancel}>
            {t(cancelling ? "running.cancelling" : "common:actions.cancel")}
          </Button>
        </div>
        <OperationTrack name={t("full.button")} percent={percent} />
      </div>
    );
  }

  if (restorePending) {
    return (
      <div className="space-y-2 border-t px-4 py-4">
        <StatusMessage tone="warning">{t("full.restorePending")}</StatusMessage>
        <Button variant="outline" disabled={restore.isPending} onClick={() => restore.mutate()}>
          {t("full.restore")}
        </Button>
      </div>
    );
  }

  // A run that fails while restoring still saves its partial report: show the newest one.
  const shownReport =
    report && savedReport && savedReport.finishedAt > report.finishedAt ? savedReport : (report ?? savedReport);
  return shownReport ? <FullBenchResult report={shownReport} application={application} /> : null;
}
