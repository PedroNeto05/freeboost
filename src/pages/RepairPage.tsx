import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CircleAlert, HardDrive, Info, ScanSearch, Wrench } from "lucide-react";
import { useTranslation } from "react-i18next";

import { PageShell } from "@/components/layout/page-shell";
import { Section, SettingsGroup } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { ToolRunControl } from "@/components/layout/tool-run-control";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { errorMessage, formatNumber } from "@/lib/format";
import { queries, REPAIR_RUN_MUTATION_KEY, useRepairRunning } from "@/lib/queries";
import { toast } from "@/lib/toast";
import type { RepairAction, RepairResult } from "@/lib/types";
import { StatusMessage } from "@/components/layout/status-message";
import { trackToolRun } from "@/stores/tool-runs";

type Verification = Extract<RepairAction, "dismScan" | "sfcVerify">;
type ConfirmedAction = Exclude<RepairAction, Verification>;

const VERIFICATIONS: Verification[] = ["dismScan", "sfcVerify"];
const CONFIRMED_ACTIONS: ConfirmedAction[] = ["dismRepair", "sfcRepair", "diskScan"];
const FOLLOW_UP: Record<Verification, ConfirmedAction> = {
  dismScan: "dismRepair",
  sfcVerify: "sfcRepair",
};
const PATH_CHECK_ID = "repair:path";

function repairFailed(action: RepairAction, result: RepairResult): boolean {
  return !(result.restartRequired || result.exitCode === 0 || (action === "diskScan" && result.exitCode === 1));
}

function ConfirmRepairButton({
  action,
  disabled,
  onConfirm,
}: {
  action: RepairAction;
  disabled: boolean;
  onConfirm: (action: RepairAction) => void;
}) {
  const { t } = useTranslation(["repair", "common"]);

  return (
    <ConfirmDialog
      trigger={
        <Button variant={action === "dismScan" || action === "sfcVerify" ? "outline" : "default"} disabled={disabled}>
          {t(`actions.${action}.button`)}
        </Button>
      }
      title={t(`actions.${action}.confirmTitle`)}
      description={`${t("confirm.duration")} ${t("confirm.scanAdvice")}`}
      confirmLabel={t("common:actions.confirm")}
      disabled={disabled}
      onConfirm={() => onConfirm(action)}
    />
  );
}

function WindowsTools() {
  const { t } = useTranslation(["repair", "common"]);
  const admin = useQuery(queries.isAdmin);
  const queryClient = useQueryClient();
  const repairRunning = useRepairRunning();
  const run = useMutation({
    mutationKey: REPAIR_RUN_MUTATION_KEY,
    mutationFn: (action: RepairAction) =>
      trackToolRun(
        `repair:${action}`,
        () => api.repairRun(action),
        (result) => (repairFailed(action, result) ? "failed" : "finished"),
      ),
    onSuccess: (result, action) => {
      const title = t(`actions.${action}.title`);
      const exit =
        result.exitCode === null
          ? t("result.noExitCode")
          : t("result.exitCode", { code: formatNumber(result.exitCode) });
      if (repairFailed(action, result)) toast.error(t("result.actionFailed", { action: title }), { description: exit });
      else if (result.restartRequired)
        toast.warning(t("result.finished", { action: title }), {
          description: `${exit}. ${t("result.restart")}`,
        });
      else toast.success(t("result.finished", { action: title }), { description: exit, persistent: true });
    },
    onError: (error, action) =>
      toast.error(t("result.actionFailed", { action: t(`actions.${action}.title`) }), {
        description: errorMessage(error),
      }),
  });
  const disabled = admin.data !== true || repairRunning;
  const execute = (action: RepairAction) => {
    if (queryClient.isMutating({ mutationKey: REPAIR_RUN_MUTATION_KEY }) === 0) run.mutate(action);
  };
  const scan = run.variables === "dismScan" || run.variables === "sfcVerify" ? run.variables : undefined;
  const imageHealth = scan === "dismScan" ? run.data?.imageHealth : null;
  const dismScanFailed = scan === "dismScan" && run.isSuccess && run.data.exitCode !== 0 && !run.data.restartRequired;
  const canOfferWithoutHealth = scan === "dismScan" ? run.data?.exitCode === 0 : Boolean(run.data?.output);
  const offerRepair =
    scan &&
    !dismScanFailed &&
    !run.data?.restartRequired &&
    (imageHealth === "repairable" || (!imageHealth && canOfferWithoutHealth));
  const diskExitCode = run.variables === "diskScan" ? run.data?.exitCode : undefined;
  const diskStatus = diskExitCode === 0 ? "clean" : diskExitCode === 1 ? "fixed" : null;
  const failed = run.isSuccess && repairFailed(run.variables, run.data);

  return (
    <Section grouped={false} className="gap-8">
      {admin.data === false ? (
        <Alert role="note">
          <Info aria-hidden="true" />
          <AlertDescription>{t("tools.admin")}</AlertDescription>
        </Alert>
      ) : null}
      <Section title={t("tools.verify")} description={t("tools.readOnly")}>
        {VERIFICATIONS.map((action) => (
          <SettingsRow
            key={action}
            leading={<ScanSearch aria-hidden="true" className="size-4 text-muted-foreground" />}
            title={t(`actions.${action}.title`)}
            description={t(`actions.${action}.description`)}
            control={
              <ToolRunControl id={`repair:${action}`}>
                <ConfirmRepairButton action={action} disabled={disabled} onConfirm={execute} />
              </ToolRunControl>
            }
          />
        ))}
      </Section>
      <Section title={t("tools.repair")} description={t("tools.order")}>
        {CONFIRMED_ACTIONS.map((action) => {
          const Icon = action === "diskScan" ? HardDrive : Wrench;
          return (
            <SettingsRow
              key={action}
              leading={<Icon aria-hidden="true" className="size-4 text-muted-foreground" />}
              title={t(`actions.${action}.title`)}
              description={action === "sfcRepair" ? undefined : t(`actions.${action}.description`)}
              control={
                <ToolRunControl id={`repair:${action}`}>
                  <ConfirmRepairButton action={action} disabled={disabled} onConfirm={execute} />
                </ToolRunControl>
              }
            />
          );
        })}
      </Section>
      {run.variables && run.isPending ? (
        <div role="status" className="flex items-start gap-2 rounded-lg border bg-card p-3">
          <Spinner aria-hidden="true" className="mt-0.5 text-primary" />
          <div className="space-y-0.5 text-sm">
            <p className="font-medium">{t("result.running", { action: t(`actions.${run.variables}.title`) })}</p>
          </div>
        </div>
      ) : null}
      {run.isError ? (
        <Alert variant="destructive">
          <CircleAlert aria-hidden="true" />
          <AlertTitle>{t("result.failed")}</AlertTitle>
          <AlertDescription>{errorMessage(run.error)}</AlertDescription>
        </Alert>
      ) : null}
      {run.variables && run.isSuccess ? (
        <section aria-label={t("result.title")} className="space-y-2 rounded-lg border bg-card p-4">
          <div role={failed ? "alert" : "status"} className="space-y-1">
            <h3 className="flex items-center gap-2 text-sm font-medium">
              {failed ? <CircleAlert aria-hidden="true" className="size-4 shrink-0 text-destructive" /> : null}
              {dismScanFailed
                ? t("result.dismScanFailed")
                : t(failed ? "result.actionFailed" : "result.finished", {
                    action: t(`actions.${run.variables}.title`),
                  })}
            </h3>
            <p className="text-xs text-muted-foreground">
              {run.data.exitCode === null
                ? t("result.noExitCode")
                : t("result.exitCode", { code: formatNumber(run.data.exitCode) })}
            </p>
            {imageHealth && imageHealth !== "repairable" ? (
              <p className="text-sm">{t(`result.imageHealth.${imageHealth}`)}</p>
            ) : null}
            {diskStatus ? <p className="text-sm">{t(`result.disk.${diskStatus}`)}</p> : null}
            {run.data.restartRequired ? <StatusMessage tone="warning">{t("result.restart")}</StatusMessage> : null}
          </div>
          {run.data.output ? (
            <pre
              role="region"
              aria-label={t("result.output")}
              className="max-h-72 overflow-y-auto rounded-md border bg-muted/40 p-3 text-xs wrap-anywhere whitespace-pre-wrap focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
            >
              {run.data.output}
            </pre>
          ) : (
            <p className="text-sm text-muted-foreground">{t("result.noOutput")}</p>
          )}
          {offerRepair ? (
            <div className="flex flex-wrap items-center justify-between gap-2 border-t pt-3">
              <p className="min-w-[12rem] flex-1 text-sm text-muted-foreground">
                {imageHealth === "repairable" ? t("result.imageHealth.repairable") : t(`result.followUp.${scan}`)}
              </p>
              <ConfirmRepairButton action={FOLLOW_UP[scan]} disabled={disabled} onConfirm={execute} />
            </div>
          ) : null}
        </section>
      ) : null}
    </Section>
  );
}

function PathDiagnostic() {
  const { t } = useTranslation("repair");
  const scan = useMutation({
    mutationFn: () => trackToolRun(PATH_CHECK_ID, api.repairScanPaths),
    onSuccess: () => toast.success(t("result.finished", { action: t("paths.check.title") }), { persistent: true }),
    onError: (error) => toast.error(t("paths.failed"), { description: errorMessage(error) }),
  });
  const openSettings = useMutation({ mutationFn: api.repairOpenEnvironmentSettings });
  const entries = scan.data?.entries;

  return (
    <Section title={t("paths.title")} description={t("paths.description")} grouped={false}>
      <SettingsGroup>
        <SettingsRow
          leading={<ScanSearch aria-hidden="true" className="size-4 text-muted-foreground" />}
          title={t("paths.check.title")}
          description={t("paths.check.description")}
          control={
            <ToolRunControl id={PATH_CHECK_ID}>
              <Button variant="outline" disabled={scan.isPending} onClick={() => scan.mutate()}>
                {scan.isPending ? <Spinner aria-hidden="true" /> : null}
                {t(scan.isPending ? "paths.check.running" : "paths.check.button")}
              </Button>
            </ToolRunControl>
          }
        />
      </SettingsGroup>
      {scan.isError ? (
        <Alert variant="destructive">
          <CircleAlert aria-hidden="true" />
          <AlertTitle>{t("paths.failed")}</AlertTitle>
          <AlertDescription>{errorMessage(scan.error)}</AlertDescription>
        </Alert>
      ) : null}
      {entries ? (
        <div className="space-y-3 rounded-lg border bg-card p-4">
          <p role="status" className="text-sm font-medium">
            {entries.length
              ? t("paths.found", { count: entries.length, total: formatNumber(entries.length) })
              : t("paths.empty")}
          </p>
          {entries.length ? (
            <>
              <ul className="max-h-64 divide-y overflow-y-auto rounded-md border px-3">
                {entries.map(({ scope, path, expandedPath, issue }, index) => (
                  <li key={`${scope}:${path}:${index}`} className="space-y-1 py-2.5">
                    <span className="inline-flex flex-wrap gap-x-2 text-xs">
                      <span className="text-muted-foreground">{t(`paths.scope.${scope}`)}</span>
                      <span className="font-medium text-warning">{t(`paths.issue.${issue}`)}</span>
                    </span>
                    <code className="block text-xs wrap-anywhere">{path}</code>
                    {expandedPath !== path ? (
                      <p className="text-xs wrap-anywhere text-muted-foreground">
                        {t("paths.expanded", { path: expandedPath })}
                      </p>
                    ) : null}
                  </li>
                ))}
              </ul>
              <div className="space-y-1.5 text-sm">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <h3 className="font-medium">{t("paths.manual.title")}</h3>
                  <Button variant="outline" disabled={openSettings.isPending} onClick={() => openSettings.mutate()}>
                    {t("paths.manual.openSettings")}
                  </Button>
                </div>
                {openSettings.isError ? (
                  <Alert variant="destructive">
                    <CircleAlert aria-hidden="true" />
                    <AlertTitle>{t("paths.manual.openFailed")}</AlertTitle>
                    <AlertDescription>{errorMessage(openSettings.error)}</AlertDescription>
                  </Alert>
                ) : null}
                <ol className="list-decimal space-y-1 ps-5 text-muted-foreground">
                  <li>{t("paths.manual.open")}</li>
                  <li>{t("paths.manual.select")}</li>
                  <li>{t("paths.manual.edit")}</li>
                </ol>
              </div>
            </>
          ) : null}
        </div>
      ) : null}
    </Section>
  );
}

export default function RepairPage() {
  const { t } = useTranslation("repair");
  return (
    <PageShell title={t("title")}>
      <WindowsTools />
      <PathDiagnostic />
    </PageShell>
  );
}
