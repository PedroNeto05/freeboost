import { useTranslation } from "react-i18next";
import type { CfgNotice } from "@/lib/cs2-cfg";
import { StatusMessage } from "@/components/layout/status-message";

/** Things in the file that keep the screen from being the whole story, in plain words. */
export function Cs2CfgNotices({ notices }: { notices: CfgNotice[] }) {
  const { t } = useTranslation("games");
  if (notices.length === 0) return null;

  const text = (notice: CfgNotice) => {
    if (notice.kind === "legacy")
      return t("cfgFile.notices.legacy", { count: notice.names.length, names: notice.names.join(", ") });
    if (notice.kind === "invalidValue" && notice.ignored)
      return t("cfgFile.notices.ignoredValue", { name: notice.name, raw: notice.raw });
    if (notice.kind === "invalidValue")
      return t("cfgFile.notices.invalidValue", { name: notice.name, raw: notice.raw });
    if (notice.kind === "exec")
      return t("cfgFile.notices.exec", { file: notice.file, settings: notice.settings.join(", ") });
    return t(`cfgFile.notices.${notice.via}`, { name: notice.name });
  };

  return (
    <ul className="flex flex-col gap-1">
      {notices.map((notice) => (
        <li key={text(notice)}>
          <StatusMessage tone="warning">{text(notice)}</StatusMessage>
        </li>
      ))}
    </ul>
  );
}
