import type { TFunction } from "i18next";

/** The host's limit on a name, in characters. */
export const CHET_NAME_MAX = 40;

/** Why the host refused to add, rename or delete a Chet. */
export function chetManageErrorText(
  t: TFunction<"modals">,
  error: { code: string; message: string },
): string {
  if (error.code === "chet_name_taken") return t("chet.manage.nameTaken");
  if (error.code === "chet_limit") return t("chet.manage.limit");
  if (error.code === "chet_not_found") return t("chet.manage.gone");
  return error.message || error.code;
}
