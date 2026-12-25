import type { Actor, RuntimeInfo } from "../../types";
import { runtimeIsWebModel } from "../../utils/runtimeCapabilities";

export type RuntimeCategory = "managed" | "native" | "web";

export function actorRuntimeCategory(
  actor?: Actor,
  runtimes?: readonly RuntimeInfo[],
): RuntimeCategory {
  if (actor?.external_session_id) return "native";
  return runtimeIsWebModel(actor?.runtime, runtimes) ? "web" : "managed";
}
