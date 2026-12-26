import { apiJson } from "./base";
import type { ActorUsageLimits } from "../../types";

export type GlobalUsageProviderPayload = {
  runtime: string;
  display_name?: string | null;
  usage?: ActorUsageLimits | null;
  error?: string | null;
  refreshable?: boolean;
};

export type GlobalUsageLimitsPayload = {
  providers?: GlobalUsageProviderPayload[];
  refreshing?: boolean;
};

export function fetchGlobalUsageLimits(refresh = false, init?: RequestInit) {
  const path = refresh ? "/api/v1/usage-limits?refresh=1" : "/api/v1/usage-limits";
  return apiJson<GlobalUsageLimitsPayload>(path, { ...init, cache: "no-store" });
}
