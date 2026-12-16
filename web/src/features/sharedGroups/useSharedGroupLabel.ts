import { useTranslation } from "react-i18next";
import type { GroupMeta } from "../../types";

/** The words a shared Group's sidebar row adds to its tooltip and accessible name. */
export function useSharedGroupLabel(group: GroupMeta): string {
  const { t } = useTranslation("layout");
  const shared = group.shared;
  if (!shared) return "";
  if (shared.owner) return t("shared.badgeOwner");
  return shared.owner_name
    ? t("shared.badgeMember", { name: shared.owner_name })
    : t("shared.badge");
}
