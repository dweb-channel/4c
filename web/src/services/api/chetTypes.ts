import type { CodexVoiceAnalystInfo } from "./codexVoice";
import type { AcpAuthenticationCode } from "../../utils/runtimeConfirmationKeys";

/** A label captured with an input. It is not an authorization or a workspace path. */
export type ChetGroupContext = { group_id: string; group_title: string; scope_key: string | null };

/** One file uploaded to a Chet's private storage and attached to a text request. */
export type ChetAttachment = {
  path: string;
  title: string;
  mime_type: string;
  bytes: number;
  sha256: string;
};

export const CHET_MAX_GROUPS = 10;
export const CHET_MAX_ATTACHMENTS = 10;

export type ChetQuote = { role: "user" | "assistant"; text: string };

export type ChetTextRequest = {
  /** Registered record ID in this Chet. Only the host can supply the excerpt. */
  reply_to?: string;
  quote?: ChetQuote;
  text: string;
  /** Legacy single-group label kept for reading older records; new messages send null. */
  context: ChetGroupContext | null;
  /** Groups explicitly mentioned via @ in this request (omitted when empty). */
  groups?: ChetGroupContext[];
  /** Uploaded attachments belonging to this Chet (omitted when empty). */
  attachments?: ChetAttachment[];
};

export type ChetOutcome = {
  generation: string;
  turn_id: string;
  status: string;
  text: string;
  error: string;
};

/** One turn of a call, written once: when it finished, or as far as it got when the call ended. */
export type ChetTranscript = {
  call_id: string;
  turn_id: string;
  /** Order in which the call first saw this turn, from 1. */
  seq: number;
  role: "user" | "assistant";
  text: string;
  final_update: boolean;
  complete: boolean;
};

/** Who wrote a Group message to Chet, as the host verified it when it registered the message. */
export type ChetGroupSender = { kind: "user" } | { kind: "actor"; actor_id: string };

/** A Group message to Chet. The Group ledger holds its text; this names where it is. */
export type ChetGroupInput = {
  group_id: string;
  group_generation: string;
  event_id: string;
  sender: ChetGroupSender;
  reply_to: string | null;
};

/**
 * A Group message as its ledger shows it now. Unavailable when the Group or the message is
 * gone, the Group was re-created, or its ledger could not be read.
 */
export type ChetGroupSource =
  | {
      status: "available";
      group_title: string;
      sender_title: string;
      text: string;
      sent_at: string;
      has_attachments: boolean;
      /** The text stops at a size limit; the Group holds the rest. */
      truncated: boolean;
      /** Sent to the user; Chet held it as an unattended copy. */
      copy?: boolean;
      /** True when the Group message explicitly asked for a reply (`request_reply`). */
      reply_requested?: boolean;
      /** Optional delivery mode from the Group ledger (`send`, `request_reply`, `mail`). */
      message_mode?: string;
      /** Explicit task links on a readable progress update, scoped to the source Group. */
      task_ids?: string[];
      /** Chet's reply to the sender that this Group's ledger shows, if any. */
      reply_event_id: string | null;
    }
  | { status: "unavailable" };

/** One attachment stored by the IM adapter before recording an IM input. */
export type ChetImAttachment = {
  kind: string;
  path: string;
  title: string;
  mime_type: string;
  bytes: number;
  sha256: string;
};

/** An IM direct message routed to Chet; its text lives in Chet history rather than a Group ledger. */
export type ChetImInput = {
  platform: string;
  robot_code: string;
  chat_id: string;
  message_id: string;
  sender_id: string;
  sender_name: string;
  group_id: string;
  text: string;
  has_attachments: boolean;
  /** Files downloaded before this input was written; absent means none. */
  attachments?: ChetImAttachment[];
  /** Count of attachments whose download failed; absent means 0. */
  attachments_failed?: number;
};

export type ChetImDeliveryStatus = "sent" | "failed" | "covered";

export type ChetImChannelConnectionState = "connected" | "checking" | "disconnected" | "rejected";

/** Summary of an IM direct chat currently routed to Chet. */
export type ChetImChannel = {
  platform: string;
  group_id: string;
  group_title: string;
  chat_id: string;
  owner_name: string;
  connection_state: ChetImChannelConnectionState;
};

type Base = { id: string; created_at: string };

/**
 * Durable facts about the global assistant. A registered input is not proof that a
 * Runtime received it, and a voice delegation is the voice model's request, not the
 * user's words.
 */
/** System-initiated input origins that do not represent a user-spoken bubble. */
export type ChetInputOrigin = "first_run" | "memory_upkeep";

export type ChetRecord =
  | (Base & { kind: "input"; request: ChetTextRequest; origin?: ChetInputOrigin })
  | (Base & {
      kind: "voice_delegation";
      delegation: { call_id: string; delegation_id: string; text: string };
    })
  /** A progress-only input is context for a later turn, never its own pending request. */
  | (Base & { kind: "group_input"; input: ChetGroupInput; progress_only?: boolean })
  /** The host took a Group message to submit: not proof that a Runtime received it. */
  | (Base & { kind: "group_dispatch"; input_id: string })
  | (Base & { kind: "im_input"; input: ChetImInput })
  /** The host took an IM message to submit: not proof that a Runtime received it. */
  | (Base & { kind: "im_dispatch"; input_id: string })
  /** Whether Chet's reply was delivered back to the originating IM direct chat. */
  | (Base & { kind: "im_delivery"; input_id: string; status: ChetImDeliveryStatus; error: string })
  | (Base & { kind: "receipt"; input_id: string; receipt: { generation: string; turn_id: string } })
  | (Base & { kind: "result"; input_ids: string[]; outcome: ChetOutcome })
  | (Base & {
      kind: "not_started";
      input_id: string;
      reason: string;
      /** A Group input whose wait for Chet expired: it was never sent. */
      wait_expired?: boolean;
    })
  | (Base & { kind: "transcript"; transcript: ChetTranscript });

/**
 * Why Hermes could not start for Chet. The host names the case and never echoes Hermes's own
 * text, paths or credentials.
 */
export const HERMES_START_PROBLEM_CODES = [
  "hermes_mcp_entry_conflict",
  "hermes_profile_unavailable",
  "hermes_cli_missing",
  "hermes_setup_required",
  "hermes_gateway_unavailable",
  "hermes_start_failed",
] as const;
export type HermesStartProblemCode = (typeof HERMES_START_PROBLEM_CODES)[number];

/** A recognized reason the last Chet start failed. */
export type ChetStartProblem =
  | { code: "claude_workspace_untrusted"; workspace: string }
  | { code: HermesStartProblemCode }
  | { code: AcpAuthenticationCode }
  | { code: "start_timeout" }
  | { code: "runtime_retired" }
  | { code: "start_failed" };

/** One plan item inside Chet's live turn snapshot. */
export type ChetLivePlanEntry = { content: string; status: string; priority?: string };

/** One tool/plan activity entry in Chet's live turn snapshot (mirrors Group headless.activity.*). */
export type ChetLiveActivity = {
  activity_id: string;
  kind: string;
  status: string;
  summary: string;
  tool_name?: string;
  raw_item_type?: string;
  command?: string;
  detail?: string;
  ts?: string;
  file_paths?: string[];
  query?: string;
  output_preview?: string;
  diff_added?: number;
  diff_removed?: number;
  plan_entries?: ChetLivePlanEntry[];
};

/** Bounded in-memory snapshot of Chet's currently active turn (not persisted to history). */
export type ChetLiveTurn = {
  turn_id: string;
  input_ids: string[];
  revision: number;
  thinking: string;
  thinking_truncated: boolean;
  activities: ChetLiveActivity[];
  text: string;
};

/** Live work the Web host can confirm right now; history holds everything else. */
export type ChetStatus = {
  generation: string | null;
  preparing: string[];
  queued: string[];
  working: string[];
  history_write_failed: boolean;
  /** A recognized reason the last Chet start failed; null while Chet runs or none is known. */
  start_problem: ChetStartProblem | null;
  /** The owner was busy, so only `preparing` is known; nothing else may be inferred. */
  owner_busy: boolean;
  /** IM direct chats routed to Chet across Groups. */
  im_channels?: ChetImChannel[];
  /** True while a one-shot Claude trust/disclaimer confirmation terminal is open for Chet. */
  confirmation_terminal?: boolean;
  /** Terminal generation ("chet-confirm-...") to attach via the analyst terminal WebSocket. */
  confirmation_generation?: string | null;
  /**
   * The user stopped Chet: nothing starts it again until they start it. With a `generation`
   * the stop has not finished yet.
   */
  manually_stopped: boolean;
  /** The Runtime the running Chet was started with; absent while none runs. */
  runtime?: string;
  /** 运行中会话实际生效的模型 ID/名称（未知为 null，不猜测）。 */
  effective_model?: string | null;
  /** 运行中会话实际生效的思考强度（未知为 null，不猜测）。 */
  effective_effort?: string | null;
  /**
   * The saved settings or the shared Profile they use changed after this Chet started. It keeps
   * its old Runtime and takes no new input until it is restarted.
   */
  restart_required?: boolean;
  /**
   * Present only after the host confirmed that the earlier session refuses to resume and no
   * Chet runs: passing it to `startChet` starts a new session instead of retrying the old one.
   */
  fresh_start_token?: string;
  /** In-memory progress snapshot for the active turn; null/absent when idle or unsupported. */
  live?: ChetLiveTurn | null;
};

export type ChetSources = ReadonlyMap<string, ChetGroupSource>;

export type ChetPage = {
  records: ChetRecord[];
  /** Group messages this page names, by their input ID. */
  sources: ChetSources;
  /** Records this page could not show: malformed, or of a kind this build does not know. */
  skipped: number;
  /** Cursor for older records; null at the start of history. */
  before: string | null;
  /** Cursor for records appended after this page. */
  after: string;
  has_more: boolean;
};

export type ChetRegistration = "inserted" | "existing";

/** What applying settings or a restart did, as the host reports it. */
export type ChetApplyOutcome = {
  analyst: CodexVoiceAnalystInfo | null;
  restarted: boolean;
  applied_live?: boolean;
  started_new_session: boolean;
  discarded_work: boolean;
};

/** The ID already names a different request; the original must be reviewed, not replaced. */
export const CHET_ID_CONFLICT = "chet_history_id_conflict";

/** The summary is for the sidebar. Only explicit per-Group periods grant coverage. */
export type ChetUnattended = {
  enabled: boolean;
  since: string | null;
  /** Missing on older hosts that have only an instance-wide switch. */
  group_since?: Record<string, string>;
};
