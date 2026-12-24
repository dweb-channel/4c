import { apiJson } from "./base";
import type { VoiceAnalystSettingsBody } from "./codexVoice";

/** One of the Chets the user added. The first Chet is not in this list. */
export type FurtherChet = {
  id: string;
  name: string;
  /** Its own folder on the host, with SOUL.md and MEMORY.md. */
  folder: string;
  runtime: string;
  created_at: string;
};

/** The route `path` of one Chet; without an ID, the first Chet's own route. */
export function chetRoute(path: string, chet?: string): string {
  return chet ? `/api/v1/chets/${encodeURIComponent(chet)}${path}` : `/api/v1${path}`;
}

export const fetchChets = () => apiJson<{ chets: FurtherChet[] }>("/api/v1/chets");

export const createChet = (name: string, settings: VoiceAnalystSettingsBody) =>
  apiJson<{ chet: FurtherChet }>("/api/v1/chets", {
    method: "POST",
    body: JSON.stringify({ name, settings }),
  });

export const renameChet = (id: string, name: string) =>
  apiJson<{ chet: FurtherChet }>(chetRoute("", id), {
    method: "PATCH",
    body: JSON.stringify({ name }),
  });

/** Stops the Chet and takes it off the list; its folder and conversation stay on the host. */
export const deleteChet = (id: string) =>
  apiJson<{ id: string; folder: string }>(chetRoute("", id), { method: "DELETE" });
