import { apiJson } from "./base";
import { chetRoute } from "./chets";

export type ChetFileId = "goals" | "soul" | "memory";

export type ChetFile = {
  file: ChetFileId;
  text: string;
  revision: string;
  /** It seems to hold a credential, so its changes are not recorded until that is gone. */
  has_secret: boolean;
};

export type ChetChangeWithheld = "secret" | "too_long";

export type ChetFileChange = {
  id: string;
  at: string;
  file: ChetFileId;
  /** `refused` was put back: only a member's message could explain it. */
  origin: "user" | "folder" | "restore" | "refused";
  excerpt: string;
  added: number;
  removed: number;
  /** Why a refused text was not kept, so it cannot be restored. */
  withheld?: ChetChangeWithheld;
};

export type ChetProactiveSettings = {
  enabled: boolean;
  interval_minutes: number;
  max_nudges: number;
};

export type ChetBriefingItem = {
  kind:
    | "done"
    | "waiting_for_person"
    | "waiting_for_user"
    | "member_stopped"
    | "no_progress"
    | "not_started";
  group_id: string;
  group_title: string;
  task_id: string;
  title: string;
  member: string;
};

export type ChetBriefing = {
  id: string;
  created_at: string;
  items: ChetBriefingItem[];
  more: number;
};

export type ChetPersonal = {
  files: ChetFile[];
  /** Goals still open. */
  goals: string[];
  /** Newest first. */
  changes: ChetFileChange[];
  proactive: ChetProactiveSettings;
  checked_at: string | null;
  /** Oldest first. */
  briefings: ChetBriefing[];
};

const route = (path: string, chet?: string) => chetRoute(`/chet/personal${path}`, chet);

export const fetchChetPersonal = (chet?: string) => apiJson<ChetPersonal>(route("", chet));

export const saveChetFile = (file: ChetFileId, text: string, base: string, chet?: string) =>
  apiJson<ChetPersonal>(route(`/files/${file}`, chet), {
    method: "PUT",
    body: JSON.stringify({ text, base_revision: base }),
  });

export const fetchChetChangeText = (id: string, chet?: string) =>
  apiJson<{ text: string }>(route(`/changes/${id}`, chet));

export const restoreChetChange = (id: string, chet?: string) =>
  apiJson<ChetPersonal>(route(`/changes/${id}/restore`, chet), { method: "POST" });

export const saveChetProactive = (settings: ChetProactiveSettings, chet?: string) =>
  apiJson<ChetPersonal>(route("/proactive", chet), {
    method: "PUT",
    body: JSON.stringify(settings),
  });
