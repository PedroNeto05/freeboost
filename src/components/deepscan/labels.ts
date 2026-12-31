// Textos do Deep Scan que o backend manda como código (id do grupo, código do motivo, código da fase).
// O resultado fica no store e pode ser mostrado depois de trocar o idioma, por isso a tradução é feita
// aqui, na hora de renderizar. Quem chama precisa usar `useTranslation()` para re-renderizar na troca.
import i18n from "@/lib/i18n";
import type { DeepScanGroup, DeepScanItem } from "@/lib/types";

/** Grupos de arquivos (`src-tauri/src/deepscan/files.rs`): têm nome, descrição, motivo e fase. */
const FILE_GROUP_IDS = [
  "temp",
  "browser_cache",
  "app_cache",
  "shader_cache",
  "crash_dumps",
  "wu_leftovers",
  "old_temp",
  "old_logs",
  "old_installers",
] as const;
/** Grupos de registro (`src-tauri/src/deepscan/registry.rs`): só nome e descrição. */
const REG_GROUP_IDS = ["reg_uninstall", "reg_muicache", "reg_run", "reg_app_paths", "reg_shared_dlls"] as const;
/** Pastas órfãs de programas (`src-tauri/src/deepscan/orphans.rs`): nome, descrição e fase; o motivo vem por item. */
const ORPHAN_GROUP_ID = "orphan_folders";

type FileGroupId = (typeof FILE_GROUP_IDS)[number];
type GroupId = FileGroupId | (typeof REG_GROUP_IDS)[number] | typeof ORPHAN_GROUP_ID;

const isFileGroup = (id: string): id is FileGroupId => (FILE_GROUP_IDS as readonly string[]).includes(id);
const isGroup = (id: string): id is GroupId =>
  isFileGroup(id) || id === ORPHAN_GROUP_ID || (REG_GROUP_IDS as readonly string[]).includes(id);

/** Nome do grupo (o id, se o backend mandar um grupo que o frontend ainda não conhece). */
export function groupName(group: DeepScanGroup): string {
  return isGroup(group.id) ? i18n.t(`deepscan:groups.${group.id}.name`) : group.id;
}

export function groupDescription(group: DeepScanGroup): string {
  return isGroup(group.id) ? i18n.t(`deepscan:groups.${group.id}.description`) : "";
}

/** Motivo comum dos itens de um grupo de arquivos (itens de registro trazem o próprio motivo). */
export function groupReason(group: DeepScanGroup): string {
  return isFileGroup(group.id) ? i18n.t(`deepscan:groups.${group.id}.reason`) : "";
}

/** Motivo de um item: o dele (registro) ou o do grupo (`fallback`). */
export function itemReason(item: DeepScanItem, fallback: string): string {
  const reason = item.reason;
  if (!reason) return fallback;
  switch (reason.code) {
    case "orphanFolder":
      return i18n.t("deepscan:reasons.orphanFolder");
    case "orphanFolderNeedsAdmin":
      return i18n.t("deepscan:reasons.orphanFolderNeedsAdmin");
    case "programUninstalled":
      return i18n.t("deepscan:reasons.programUninstalled", { program: reason.program ?? "", path: reason.path });
    case "missingExecutable":
      return i18n.t("deepscan:reasons.missingExecutable", { path: reason.path });
    case "brokenStartup":
      return i18n.t("deepscan:reasons.brokenStartup", { path: reason.path });
    case "missingSharedFile":
      return i18n.t("deepscan:reasons.missingSharedFile", { path: reason.path });
  }
  return fallback;
}

/** Texto da fase do progresso (`undefined` = ainda sem evento: "Preparando varredura…"). */
export function phaseLabel(phase: string | undefined): string {
  if (phase === "registry") return i18n.t("deepscan:scanning.phases.registry");
  if (phase === "done") return i18n.t("deepscan:scanning.phases.done");
  if (phase === ORPHAN_GROUP_ID) return i18n.t("deepscan:groups.orphan_folders.phase");
  if (phase && isFileGroup(phase)) return i18n.t(`deepscan:groups.${phase}.phase`);
  return i18n.t("deepscan:scanning.preparing");
}
