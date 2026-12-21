import { useTranslation } from "react-i18next";
import type { GroupMeta } from "../../types";

export function sidebarTitleKey(group: GroupMeta): string {
  return String(group.title || group.group_id || "")
    .trim()
    .toLowerCase();
}

/** 找出侧栏里重复出现的展示标题，仅在同名有歧义时提示共享来源。 */
export function findDuplicateGroupTitles(groups: readonly GroupMeta[]): Set<string> {
  const counts = new Map<string, number>();
  for (const group of groups) {
    const key = sidebarTitleKey(group);
    if (!key) continue;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const duplicates = new Set<string>();
  for (const [key, count] of counts) {
    if (count > 1) duplicates.add(key);
  }
  return duplicates;
}

/** The row and its badge share one accessible name, including read-only history. */
export function useSharedGroupLabel(group: GroupMeta, showSource = false) {
  const { t } = useTranslation("layout");
  const shared = group.shared;
  const readOnlyLabel = shared?.read_only ? t("shared.readOnly") : "";
  const ownerName = shared?.owner_name?.trim() || "";
  const ownership = !shared
    ? ""
    : shared.owner
      ? t("shared.badgeOwner")
      : ownerName
        ? t("shared.badgeMember", { name: ownerName })
        : t("shared.badge");
  // 仅在同名有歧义且有已知来源时返回短标签；老服务无来源时留空，沿用原共享图标。
  const sourceLabel =
    showSource && shared
      ? shared.owner
        ? t("shared.owner")
        : ownerName
          ? t("shared.sourceOwner", { name: ownerName })
          : ""
      : "";
  return {
    sharedLabel: [ownership, readOnlyLabel].filter(Boolean).join(" · "),
    readOnlyLabel,
    sourceLabel,
  };
}
