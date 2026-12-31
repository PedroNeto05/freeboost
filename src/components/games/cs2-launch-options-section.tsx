import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { useQuery } from "@tanstack/react-query";
import { Copy, Info } from "lucide-react";
import { toast } from "@/lib/toast";
import { Cs2AutoexecPanel } from "@/components/games/cs2-autoexec-panel";
import { StatusMessage } from "@/components/layout/status-message";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import {
  LAUNCH_GROUPS,
  LAUNCH_LANGUAGES,
  LAUNCH_OPTIONS,
  buildLaunchOptions,
  formatLaunchOption,
  getDefaultSelectedIds,
  launchOptionHint,
  launchOptionRawValue,
  toggleLaunchOption,
  validateOptionValue,
  type LaunchOption,
  type LaunchOptionId,
  type LaunchOptionValues,
  type LaunchValidationError,
} from "@/lib/cs2-launch-options";
import { cs2AutoexecQuery, queries } from "@/lib/queries";
import { cn } from "@/lib/utils";

const STEP_KEYS = ["one", "two", "three", "four"] as const;

const isMissing = (error: LaunchValidationError) => error === "required" || error === "requiredLanguage";

const uniqueDescending = (list: number[]) => [...new Set(list)].sort((a, b) => b - a);

/** Values the monitor accepts, offered as suggestions in the number fields. */
function useMonitorSuggestions(): Partial<Record<LaunchOptionId, number[]>> {
  // Cache only (read once when the app opens): this section never calls the backend for it.
  const { data } = useQuery({ ...queries.cs2bench, enabled: false });
  const modes = data?.screen?.resolutions ?? [];
  const rates = uniqueDescending(modes.flatMap((mode) => mode.rates.map((rate) => Math.round(rate.hz))));
  return {
    width: uniqueDescending(modes.map((mode) => mode.width)),
    height: uniqueDescending(modes.map((mode) => mode.height)),
    freq: rates,
    refresh: rates,
  };
}

export function Cs2LaunchOptionsSection() {
  const { t, i18n } = useTranslation("games");
  const idPrefix = useId();
  const [selected, setSelected] = useState(getDefaultSelectedIds);
  const [values, setValues] = useState<LaunchOptionValues>({});
  const [createAutoexec, setCreateAutoexec] = useState(false);
  const suggestions = useMonitorSuggestions();
  const languageNames = new Intl.DisplayNames([i18n.language], { type: "language" });

  const execOption = LAUNCH_OPTIONS.find((option) => option.id === "exec")!;
  const execName = values.exec ?? "";
  const showAutoexec = selected.includes("exec") && validateOptionValue(execOption, values).valid;
  // Reads the cfg folder only while the field is on screen with a usable name.
  const autoexec = useQuery({ ...cs2AutoexecQuery(execName), enabled: showAutoexec });
  // With the box ticked and autoexec.cfg running the CFG, the line runs autoexec instead.
  const viaAutoexec = createAutoexec && showAutoexec && autoexec.data?.runsCfg === true;
  const outputValues = viaAutoexec ? { ...values, exec: "autoexec" } : values;
  const commandLine = buildLaunchOptions(selected, outputValues);
  // Ticked options still without a value, or with a wrong one: they block Copy and are named next to it.
  const missing: string[] = [];
  const wrong: string[] = [];
  for (const option of LAUNCH_OPTIONS) {
    const result = validateOptionValue(option, values);
    if (!selected.includes(option.id) || result.valid) continue;
    (isMissing(result.error) ? missing : wrong).push(option.token);
  }
  const canCopy = commandLine !== "" && missing.length === 0 && wrong.length === 0;
  const pendingId = `${idPrefix}-pending`;
  const pending = [
    missing.length > 0 && t("launchOptions.missingValues", { names: missing.join(", ") }),
    wrong.length > 0 && t("launchOptions.invalidValues", { names: wrong.join(", ") }),
  ].filter(Boolean);

  const copy = async (text: string, done: string) => {
    try {
      await navigator.clipboard.writeText(text);
      toast.success(done);
    } catch {
      toast.error(t("launchOptions.copyFailed"));
    }
  };

  const renderField = (option: LaunchOption, invalid: boolean, messageId: string | undefined) => {
    const { param } = option;
    if (!param) return null;
    const shared = {
      "aria-label": t(`launchOptions.items.${option.id as "exec"}.valueLabel`),
      "aria-invalid": invalid,
      "aria-describedby": messageId,
    };
    const value = launchOptionRawValue(option, values);
    const setValue = (next: string) => setValues((current) => ({ ...current, [option.id]: next }));

    if (param.kind === "language") {
      return (
        <Select value={value} onValueChange={setValue}>
          <SelectTrigger {...shared} className="w-56 max-w-full">
            <SelectValue placeholder={t("launchOptions.languagePlaceholder")} />
          </SelectTrigger>
          <SelectContent>
            {Object.entries(LAUNCH_LANGUAGES).map(([code, tag]) => (
              <SelectItem key={code} value={code}>
                {languageNames.of(tag)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      );
    }

    const listed = suggestions[option.id];
    const listId = listed?.length ? `${idPrefix}-${option.id}-suggestions` : undefined;
    return (
      <>
        <Input
          {...shared}
          type="text"
          inputMode={param.kind === "int" ? "numeric" : undefined}
          value={value}
          placeholder={t("launchOptions.example", {
            value: param.kind === "cfg" ? t("launchOptions.cfgExample") : param.example,
          })}
          list={listId}
          onChange={(event) => setValue(event.target.value)}
          className={cn("max-w-full font-mono", param.kind === "int" ? "w-36" : "w-56")}
        />
        {listId && (
          <datalist id={listId}>
            {listed!.map((suggestion) => (
              <option key={suggestion} value={suggestion}>
                {suggestion}
              </option>
            ))}
          </datalist>
        )}
      </>
    );
  };

  const renderOption = (option: LaunchOption) => {
    const { id, token, note } = option;
    const checked = selected.includes(id);
    const checkboxId = `${idPrefix}-${id}`;
    const descriptionId = `${checkboxId}-description`;
    const noteId = `${checkboxId}-note`;
    const errorId = `${checkboxId}-error`;
    const validation = validateOptionValue(option, values);
    const touched = (values[id] ?? "") !== "";
    const error = !validation.valid && (checked || touched) ? validation.error : undefined;
    const noteText = note ? t(`launchOptions.items.${id as "high"}.note`) : "";
    // +fps_max is ticked from the start: its explanation shows on the line only for 0 (no limit).
    const uncapped = id === "fpsMax" && validation.valid && validation.value === "0";
    const showNote = checked && uncapped;
    const warning = note === "warning" || uncapped;
    // An empty field is not a mistake yet: red only for something typed that can't be used.
    const empty = error !== undefined && isMissing(error);
    const hint = launchOptionHint(id, selected);
    const single = formatLaunchOption(option, outputValues);

    return (
      <div key={id} className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3">
        <Checkbox
          id={checkboxId}
          checked={checked}
          onCheckedChange={(state) => setSelected((current) => toggleLaunchOption(current, id, state === true))}
          aria-describedby={showNote ? `${descriptionId} ${noteId}` : descriptionId}
          className="self-center"
        />
        <div className="flex min-h-10 min-w-0 items-center gap-2">
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
            <Label
              htmlFor={checkboxId}
              className={cn("min-w-0 cursor-pointer font-normal", option.param && "min-w-44")}
            >
              <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-sm break-all">{token}</code>
            </Label>
            {renderField(option, Boolean(error) && !empty, error ? errorId : undefined)}
            {note && (
              <Popover>
                <PopoverTrigger asChild>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    aria-label={t("launchOptions.infoButton", { name: token })}
                  >
                    <Info
                      aria-hidden="true"
                      className={cn(warning ? "size-4 text-warning" : "size-4 text-muted-foreground")}
                    />
                  </Button>
                </PopoverTrigger>
                <PopoverContent collisionPadding={16} className="w-80 max-w-[calc(100vw-2rem)] p-3 leading-relaxed">
                  {noteText}
                </PopoverContent>
              </Popover>
            )}
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="shrink-0 disabled:border-transparent disabled:bg-transparent disabled:opacity-40"
            aria-label={t("launchOptions.copyOption", { name: token })}
            disabled={!single}
            onClick={() => void copy(single, t("launchOptions.copiedOption", { text: single }))}
          >
            <Copy aria-hidden="true" />
          </Button>
        </div>
        <div className="col-start-2 flex min-w-0 flex-col gap-1 text-sm leading-relaxed">
          <p id={descriptionId} className="text-muted-foreground">
            {t(`launchOptions.items.${id}.description`)}
          </p>
          {showNote && (
            <StatusMessage id={noteId} tone="warning">
              {noteText}
            </StatusMessage>
          )}
          {hint && (
            <StatusMessage role="status" tone="warning">
              {t(`launchOptions.hints.${hint}`)}
            </StatusMessage>
          )}
          {error &&
            (empty ? (
              <p id={errorId} className="text-muted-foreground">
                {t(`launchOptions.validation.${error}`)}
              </p>
            ) : (
              <StatusMessage id={errorId} role="alert" tone="error">
                {t(
                  `launchOptions.validation.${error}`,
                  option.param?.kind === "int" ? { min: option.param.min, max: option.param.max } : {},
                )}
              </StatusMessage>
            ))}
          {id === "exec" && showAutoexec && (
            <Cs2AutoexecPanel
              name={execName}
              status={autoexec.data}
              readError={autoexec.error}
              onCheckAgain={() => void autoexec.refetch()}
              create={createAutoexec}
              onCreateChange={setCreateAutoexec}
            />
          )}
        </div>
      </div>
    );
  };

  return (
    <section>
      <h2 className="sr-only">{t("launchOptions.title")}</h2>
      {/* Not SettingsGroup: its overflow-hidden would keep the bar below from sticking. */}
      <div className="flex min-w-0 flex-col rounded-lg border bg-card">
        {/* scroll-mb keeps a focused control above the sticky bar. */}
        <div
          className="flex flex-col gap-6 px-4 py-4 [&_button]:scroll-mb-28 [&_input]:scroll-mb-28"
          role="group"
          aria-label={t("launchOptions.optionsGroupLabel")}
        >
          {LAUNCH_GROUPS.map((group) => (
            <div key={group} className="flex flex-col gap-4" role="group" aria-labelledby={`${idPrefix}-${group}`}>
              <div className="flex flex-col gap-1">
                <h3 id={`${idPrefix}-${group}`} className="text-[15px] font-semibold text-foreground">
                  {t(`launchOptions.groups.${group}`)}
                </h3>
                {group === "screen" && (
                  <p className="text-sm leading-relaxed text-muted-foreground">{t("launchOptions.screenPriority")}</p>
                )}
              </div>
              {LAUNCH_OPTIONS.filter((option) => option.group === group).map(renderOption)}
            </div>
          ))}
        </div>

        <div data-launch-output className="sticky bottom-0 z-10 flex flex-col gap-1 border-t bg-card px-4 py-3">
          <div className="flex items-center gap-2">
            <Label htmlFor={`${idPrefix}-output`} className="sr-only shrink-0 text-[15px] font-semibold md:not-sr-only">
              {t("launchOptions.outputLabel")}
            </Label>
            <Input
              id={`${idPrefix}-output`}
              readOnly
              value={commandLine}
              placeholder={t("launchOptions.emptyOutput")}
              className="min-w-0 flex-1 bg-muted/40 font-mono"
            />
            <Button
              type="button"
              variant="outline"
              disabled={!canCopy}
              aria-describedby={pending.length > 0 ? pendingId : undefined}
              onClick={() => void copy(commandLine, t("launchOptions.copied"))}
              className="shrink-0"
            >
              <Copy aria-hidden="true" />
              {t("launchOptions.copyButton")}
            </Button>
          </div>
          {pending.length > 0 && (
            <p id={pendingId} role="status" className="text-sm text-muted-foreground">
              {pending.join(" · ")}
            </p>
          )}
        </div>

        <div className="flex flex-col gap-2 rounded-b-lg border-t px-4 py-4">
          <h3 className="text-[15px] font-semibold text-foreground">{t("launchOptions.stepsTitle")}</h3>
          <ol className="list-decimal space-y-1.5 pl-5 text-sm leading-relaxed text-muted-foreground">
            {STEP_KEYS.map((step) => (
              <li key={step}>{t(`launchOptions.steps.${step}`)}</li>
            ))}
          </ol>
        </div>
      </div>
    </section>
  );
}
