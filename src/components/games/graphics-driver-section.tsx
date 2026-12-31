import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { Section } from "@/components/layout/section";
import { CollapsibleHeader } from "@/components/layout/collapsible-header";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent } from "@/components/ui/collapsible";
import { api } from "@/lib/api";
import { errorMessage, formatNumber } from "@/lib/format";
import { GPU_SETTINGS_KEY, queries } from "@/lib/queries";
import type { GpuSettingsGroup, GpuVendor, GpuVendorSettings } from "@/lib/types";
import { GpuApplyButton, GpuRevertButton } from "./graphics-driver-apply";
import {
  currentValue,
  type GpuFamily,
  gpuFamily,
  groupPath,
  recommendations,
  settingStatus,
} from "./graphics-driver-settings";
import { InfoPopover } from "@/components/layout/info-popover";
import { StatusMessage } from "@/components/layout/status-message";

const statusColor = {
  matches: "font-medium text-success",
  improve: "font-medium text-warning",
  preference: "text-muted-foreground",
  manual: "text-muted-foreground",
};

type DriverGroupProps = { vendor: GpuVendor; group: GpuSettingsGroup; family: GpuFamily; open: boolean };

function DriverGroup({ vendor, group, family, open }: DriverGroupProps) {
  const { t } = useTranslation("graphicsDriver");
  const scope = t(`scope.${group.scope}`);
  const title = group.name ? t("namedGroup", { scope, name: group.name }) : scope;
  const path = groupPath(vendor, group.scope);

  return (
    <Collapsible defaultOpen={open} className="overflow-hidden rounded-md border bg-card">
      <div className="flex items-center">
        <CollapsibleHeader className="min-w-0 flex-1 rounded-none px-3">{title}</CollapsibleHeader>
        {path ? (
          <div className="shrink-0 pr-2">
            <InfoPopover label={t("pathInfo", { group: title })}>{t(`path.${path}`)}</InfoPopover>
          </div>
        ) : null}
      </div>
      <CollapsibleContent className="border-t">
        <table aria-label={title} className="w-full table-fixed text-start text-sm break-words">
          <thead className="bg-muted/40 text-xs text-muted-foreground">
            <tr className="text-start">
              <th scope="col" className="w-[30%] px-3 py-2 text-start font-medium">
                {t("columns.setting")}
              </th>
              <th scope="col" className="w-[22%] px-3 py-2 text-start font-medium">
                {t("columns.current")}
              </th>
              <th scope="col" className="w-[29%] px-3 py-2 text-start font-medium">
                {t("columns.recommended")}
              </th>
              <th scope="col" className="w-[19%] px-3 py-2 text-start font-medium">
                {t("columns.status")}
              </th>
            </tr>
          </thead>
          <tbody className="divide-y">
            {recommendations(vendor, group.scope, family).map((setting) => {
              const value = currentValue(setting.id, group.readings[setting.id]);
              const status = settingStatus(setting, value.label);
              const settingTitle = t(`setting.${setting.id}.title`);
              return (
                <tr key={setting.id} className="align-top">
                  <th scope="row" className="px-3 py-2.5 text-start font-medium">
                    {settingTitle}
                    {setting.path ? (
                      <span className="mt-0.5 block text-xs font-normal text-muted-foreground">
                        {t(`path.${setting.path}`)}
                      </span>
                    ) : null}
                  </th>
                  <td className="px-3 py-2.5">
                    {value.number === undefined
                      ? t(`value.${value.label}`)
                      : t(`value.${value.label}`, { number: formatNumber(value.number) })}
                  </td>
                  <td className="px-3 py-2.5">
                    <div className="flex items-start gap-1">
                      <span className="min-w-0">{t(`value.${setting.recommended}`)}</span>
                      <InfoPopover label={t("recommendationInfo", { setting: settingTitle })}>
                        <p>{t(`evidence.${setting.evidence}`)}</p>
                        {setting.id === "freeSync" ? <p>{t("amdVrr")}</p> : null}
                      </InfoPopover>
                    </div>
                    <p className="mt-0.5 text-sm leading-relaxed text-muted-foreground">
                      {t(
                        setting.reason
                          ? `setting.${setting.id as "antiLag" | "lowLatency"}.${setting.reason}`
                          : `setting.${setting.id}.reason`,
                      )}
                    </p>
                  </td>
                  <td className={`px-3 py-2.5 ${statusColor[status]}`}>{t(`status.${status}`)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </CollapsibleContent>
    </Collapsible>
  );
}

function VendorSettings({ report }: { report: GpuVendorSettings }) {
  const { t } = useTranslation("graphicsDriver");
  const groups = [...report.groups];
  for (const scope of ["global", "display"] as const) {
    if (!groups.some((group) => group.scope === scope)) groups.push({ scope, name: null, readings: {} });
  }
  const openScope = groups.some((group) => group.scope === "cs2") ? "cs2" : "global";
  return (
    <div className="flex flex-col gap-2 rounded-lg border bg-card p-3">
      <div>
        <h3 className="text-sm font-medium">{t(`vendor.${report.vendor}`)}</h3>
        <p className="text-xs text-muted-foreground">{report.adapters.join(" · ")}</p>
      </div>
      {report.state !== "ok" && <StatusMessage tone="warning">{t(`state.${report.state}`)}</StatusMessage>}
      {report.profileState && report.profileState !== "ok" && (
        <p className="text-xs text-muted-foreground">
          {t(report.profileState === "unsupported" ? "profileUnsupported" : "profileError")}
        </p>
      )}
      {report.vendor === "amd" && <p className="text-xs text-muted-foreground">{t("amdScope")}</p>}
      {groups.map((group, index) => (
        <DriverGroup
          key={`${group.scope}-${group.name ?? ""}-${index}`}
          vendor={report.vendor}
          group={group}
          // AMD global groups carry the card name; NVIDIA profiles apply to every adapter.
          family={gpuFamily(report.vendor, group.name && group.scope !== "display" ? [group.name] : report.adapters)}
          open={group.scope === openScope}
        />
      ))}
    </div>
  );
}

export function GraphicsDriverSection() {
  const { t } = useTranslation("graphicsDriver");
  // Never reads on mount, focus, language switch or a timer. The last snapshot stays in the app cache.
  const { data, isFetching, isError, refetch } = useQuery({
    queryKey: GPU_SETTINGS_KEY,
    queryFn: api.readGpuSettings,
    enabled: false,
    retry: false,
  });
  // What "Apply recommended" would change. Read right after the settings, and only for AMD.
  const plan = useQuery({
    queryKey: [...GPU_SETTINGS_KEY, "plan"],
    queryFn: api.gpuSettingsPlan,
    enabled: false,
    retry: false,
  });
  const backups = useQuery(queries.gpuBackups);
  const amd = data?.vendors.some((report) => report.vendor === "amd" && report.state === "ok") ?? false;
  const read = async () => {
    const result = await refetch();
    if (!result.isError && result.data?.vendors.some((report) => report.vendor === "amd" && report.state === "ok")) {
      await plan.refetch();
    }
  };
  const reading = isFetching || plan.isFetching;
  const hasBackup = backups.isError || !!backups.data?.length;

  return (
    <Section
      title={t("title")}
      grouped={false}
      titleAddon={<InfoPopover label={t("info")}>{t("description")}</InfoPopover>}
      actions={
        <>
          <Button variant="outline" disabled={reading} onClick={() => void read()}>
            {t(reading ? "reading" : data ? "reread" : "read")}
          </Button>
        </>
      }
    >
      {(isError || data?.detectionFailed) && (
        <StatusMessage role="status" tone="warning">
          {t("state.apiError")}
        </StatusMessage>
      )}
      {data && !data.detectionFailed && data.vendors.length === 0 && (
        <p role="status" className="text-sm text-muted-foreground">
          {t("noCard")}
        </p>
      )}
      {data?.hybrid && data.vendors.length > 0 && <p className="text-sm text-muted-foreground">{t("hybrid")}</p>}
      {amd && !reading && plan.isError && (
        <StatusMessage role="status" tone="warning">
          {errorMessage(plan.error)}
        </StatusMessage>
      )}
      {amd && !reading && plan.isSuccess && plan.data.length === 0 && (
        <p role="status" className="text-sm text-muted-foreground">
          {t("apply.nothing")}
        </p>
      )}
      {(hasBackup || (amd && !!plan.data?.length)) && (
        <div className="flex flex-wrap gap-2">
          {amd && !!plan.data?.length && <GpuApplyButton plan={plan.data} after={() => void read()} />}
          {hasBackup && <GpuRevertButton after={() => void (data && read())} />}
        </div>
      )}
      {data?.vendors.map((report) => (
        <VendorSettings key={report.vendor} report={report} />
      ))}
    </Section>
  );
}
