import { useMemo } from "react";
import type { Actor } from "../types";
import { CHET_NAME, CHET_PRINCIPAL } from "../utils/chetIdentity";
import { sharedGroupDisplayNames, type SharedDisplayGroup } from "../utils/memberDisplayNames";

/** Keep member display names stable across message updates without attaching IDs. */
export function useActorDisplayNameMap(
  actors: readonly Pick<Actor, "id" | "title">[],
  shared?: SharedDisplayGroup | null,
): Map<string, string> {
  return useMemo(() => sharedGroupDisplayNames(actors, shared), [actors, shared]);
}

/**
 * Get display name for a recipient token.
 * Special tokens (@all, @foreman, @peers, user) are returned as-is; Chet's stored
 * identity reads as its name.
 */
export function getRecipientDisplayName(
  token: string,
  displayNameMap: Map<string, string>,
): string {
  if (token === CHET_PRINCIPAL) return CHET_NAME;
  if (token.startsWith("@") || token === "user") {
    return token;
  }
  return displayNameMap.get(token) || token;
}
