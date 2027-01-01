// Shared type definitions for CCCC Web UI
import type { Actor, ActorAvatarBadge } from "./actors";
import type { TaskWaitingOn } from "./context";

// Theme types
export type Theme = "light" | "dark" | "system" | "solar";
export type TextScale = 70 | 90 | 100 | 125;

export type GroupRuntimeStatus = {
  lifecycle_state: "active" | "idle" | "paused" | "stopped" | string;
  /** False when the daemon could not observe some managed member. The observation fields
   * below are then omitted: whether anything runs is not known. */
  available?: boolean;
  runtime_running?: boolean;
  running_actor_count?: number;
  has_running_foreman?: boolean;
};

export type GroupMeta = {
  group_id: string;
  title?: string;
  topic?: string;
  active_scope_url?: string;
  updated_at?: string;
  created_at?: string;
  running?: boolean;
  state?: "active" | "idle" | "paused" | "stopped";
  runtime_status?: GroupRuntimeStatus;
  /**
   * The Group's enabled members with only the fields a sidebar bar reads, named and valued as
   * in the member list. An older daemon leaves it out; `[]` means there are none.
   */
  actor_summaries?: Actor[];
  /** Present for a Group shared with other people's CCCC (CCCC_SHARED_GROUP_V1). */
  shared?: {
    owner: boolean;
    read_only: boolean;
    wire_group?: string;
    owner_name?: string;
    /** This replica's own handle. */
    handle?: string;
    /** Each removed member's last accepted seq; later events are revoked (§15). */
    revoked?: Record<string, number>;
  };
};

export type WorkspaceGitStatus =
  | "modified"
  | "added"
  | "deleted"
  | "renamed"
  | "untracked"
  | "conflicted";

export type WorkspaceEntry = {
  name: string;
  path: string;
  is_dir: boolean;
  is_symlink?: boolean;
  unavailable?: "missing" | "outside_scope" | "unreadable" | "unsupported";
  mime_type?: string;
  size?: number;
  git_status?: WorkspaceGitStatus;
  /** A clean directory whose subtree contains changes. */
  git_dirty_descendant?: boolean;
  ignored?: boolean;
};

export type WorkspaceListing = {
  scope_key: string;
  scope_url: string;
  root_path: string;
  path: string;
  parent: string | null;
  items: WorkspaceEntry[];
};

export type WorkspaceFile = {
  scope_key: string;
  scope_url: string;
  path: string;
  content: string;
  bytes: number;
  mime_type: string;
  binary: boolean;
  truncated: boolean;
  /** Digest of the bytes this content was read from; echoed back on save. */
  sha256: string;
};

export type SharedAgentPresenceState = "free" | "working" | "blocked" | "stopped" | "unknown";

export type SharedGroupAgent = {
  id: string;
  handle: string;
  title: string;
  enabled: boolean;
  runtime?: string;
  foreman?: boolean;
};
export type SharedGroupPerson = { handle: string; name: string; removed: boolean; owner?: boolean };

export type GroupDoc = {
  shared_group?: {
    owner?: boolean;
    handle: string;
    wire_group?: string;
    joined_ms?: number;
    /** Local destination for a new, unaddressed human message. Does not grant a role. */
    local_foreman_id?: string | null;
    read_only: boolean;
    people: SharedGroupPerson[];
    agents?: SharedGroupAgent[];
  };
  generation?: string;
  /** Names the generation of a Group created before generations were stored. */
  created_at?: string;
  group_id: string;
  title?: string;
  topic?: string;
  active_scope_key?: string;
  scopes?: Array<{ scope_key?: string; url?: string; label?: string }>;
  running?: boolean;
  state?: "active" | "idle" | "paused" | "stopped";
  runtime_status?: GroupRuntimeStatus;
  runtime_switches?: Array<{ actor_id?: string; actor_generation?: string; pending?: boolean }>;
};

// Server-backed attachment metadata carried by canonical ledger events.
export type EventAttachment = {
  kind?: string;
  path?: string;
  title?: string;
  bytes?: number;
  mime_type?: string;
  local_preview_url?: string;
};

// Local-only preview attachment used by optimistic messages before upload confirmation.
export type OptimisticAttachment = {
  kind?: string;
  path?: string;
  title?: string;
  bytes?: number;
  mime_type?: string;
  local_preview_url: string;
};

export type MessageAttachment = EventAttachment | OptimisticAttachment;

export type MessageRef = { kind?: string; [key: string]: unknown };

export type PresentationRefStatus = "open" | "needs_user" | "resolved";

export type PresentationRefSnapshot = {
  path: string;
  mime_type?: string;
  bytes?: number;
  sha256?: string;
  width?: number;
  height?: number;
  captured_at?: string;
  source?: string;
};

export type PresentationMessageRef = MessageRef & {
  kind: "presentation_ref";
  v?: number;
  slot_id: string;
  label?: string;
  locator_label?: string;
  title?: string;
  card_type?: string;
  status?: PresentationRefStatus | string;
  href?: string;
  excerpt?: string;
  locator?: Record<string, unknown>;
  snapshot?: PresentationRefSnapshot;
};

export type VoiceDocumentMessageRef = MessageRef & {
  kind: "voice_document_ref";
  v?: number;
  group_id: string;
  document_path: string;
  document_id?: string;
  title?: string;
};

export type TaskMessageRef = MessageRef & {
  kind: "task_ref";
  task_id: string;
  title?: string;
  status?: string;
  waiting_on?: TaskWaitingOn | null;
  handoff_to?: string | null;
};

export type LocalGroupRouteMessageRef = MessageRef & {
  kind: "local_group_route";
  group_id: string;
  group_title?: string;
  token?: string;
};

export type ConnectGroupMessageRef = MessageRef & {
  kind: "connect_group_ref";
  instance_id: string;
  instance_name?: string;
  group_id: string;
  group_title?: string;
  token?: string;
};

export type StreamingPlanEntry = {
  content: string;
  status: "pending" | "in_progress" | "completed" | string;
  priority?: string;
};

export type StreamingActivity = {
  id: string;
  kind:
    | "queued"
    | "thinking"
    | "plan"
    | "read"
    | "search"
    | "web"
    | "command"
    | "patch"
    | "tool"
    | "reply"
    | string;
  status: "started" | "updated" | "completed" | "failed" | string;
  summary: string;
  detail?: string;
  ts?: string;
  raw_item_type?: string;
  tool_name?: string;
  server_name?: string;
  command?: string;
  cwd?: string;
  file_paths?: string[];
  query?: string;
  plan_entries?: StreamingPlanEntry[];
  output_preview?: string;
  diff_added?: number;
  diff_removed?: number;
};

export type HeadlessPreviewBlock = {
  id: string;
  streamId: string;
  streamPhase: string;
  text: string;
  updatedAt: string;
  completed: boolean;
  transient: boolean;
};

export type HeadlessPreviewSession = {
  actorId: string;
  pendingEventId: string;
  currentStreamId: string;
  phase: string;
  streamPhase: string;
  updatedAt: string;
  latestText: string;
  transcriptBlocks: HeadlessPreviewBlock[];
  activities: StreamingActivity[];
};

// Chat message payload
export type MessageMode = "send" | "request_reply" | "mail";

// The canonical Connect envelope fields needed by message status projections.
export type ConnectMessageRouting = {
  delivery_id: string;
  source: { instance_id: string; device_id: string; group_id: string };
  target: { instance_id: string; device_id: string; group_id: string };
  sender: { id: string; generation: string };
  recipients: Array<{ id: string; generation: string }>;
  reply_to?: { event_id: string; delivery_id: string } | null;
};

export type UserReplyRequestStatus = {
  question: "valid" | "none" | "unavailable";
  requester: "available" | "unavailable" | "unknown" | "unsupported";
  reply_event_id?: string;
  reply_by?: "user" | "svc:chet";
  reply_route?: "composer";
  cancel_reason?: string;
};

export type ChatMessageData = {
  sg?: { author?: string; seq?: number; wire_group?: string; hlc?: string };
  /** 共享工作组中仅落本机的 Chet 往来消息，不进签名链、不同步给其他成员。 */
  local_only?: boolean;
  group_chat?: boolean;
  connect_message?: ConnectMessageRouting;
  /** Host-written; "voice_relay" marks a user message the Group voice relay composed. */
  origin?: string;
  text?: string;
  insight?: string;
  to?: string[];
  message_mode?: MessageMode;
  /** A routine Group update for Chet, recorded without asking for a reply. */
  progress_only?: boolean;
  question?: unknown;
  sender_title?: string;
  sender_runtime?: string;
  sender_avatar_path?: string;
  sender_avatar_badge?: ActorAvatarBadge | null;
  source_platform?: string;
  source_user_id?: string;
  source_user_name?: string;
  reply_to?: string;
  stream_id?: string;
  stream_phase?: string;
  pending_event_id?: string;
  pending_placeholder?: boolean;
  client_id?: string;
  suggested_user_message?: string;
  quote_text?: string;
  src_group_id?: string;
  src_group_title?: string;
  src_instance_id?: string;
  src_instance_name?: string;
  src_event_id?: string;
  dst_group_id?: string;
  dst_group_title?: string;
  dst_instance_id?: string;
  dst_instance_name?: string;
  dst_actor_titles?: Record<string, string>;
  dst_to?: string[];
  dst_message_mode?: MessageMode;
  dst_reply_to?: string;
  dst_event_id?: string;
  remote_event_id?: string;
  activities?: StreamingActivity[];
  refs?: MessageRef[];
  attachments?: MessageAttachment[];
};

export type DeliveryEvidence = "terminal_written" | "channel_accepted";

export type DeliveryWaitingReason =
  | "actor_busy"
  | "group_paused"
  | "group_stopped"
  | "member_disabled"
  | "runtime_switch"
  | "not_submitted";

export type ObligationStatus = {
  replied: boolean;
  reply_requested: boolean;
  cancelled: boolean;
  delivery_state: "" | "claimed" | "accepted" | "failed" | "ambiguous" | string;
  delivery_reason?: string;
  /** Daemon-defined cause of a failed or uncertain delivery (CCCS §6.5). */
  delivery_reason_code?: string;
  delivery_evidence?: DeliveryEvidence | string;
  waiting_reason?: DeliveryWaitingReason | string;
  delivery_priority?: "steer" | "next";
};

// Mail read receipt payload
export type MailReadData = { actor_id?: string; event_id?: string };

// Ledger event data union
export type LedgerEventData = ChatMessageData | MailReadData | Record<string, unknown>;

export type ConnectDeliveryStatus = {
  state: "queued" | "sent" | "failed" | "unconfirmed";
  error?: string | null;
  remote_event_id?: string | null;
};

export type LedgerEvent = {
  _shared_history?: boolean;
  id?: string;
  ts?: string;
  kind?: string;
  group_id?: string;
  scope_key?: string;
  by?: string;
  data?: LedgerEventData;
  _streaming?: boolean;
  _read_status?: Record<string, boolean>;
  _obligation_status?: Record<string, ObligationStatus>;
  _user_request?: UserReplyRequestStatus;
  _retired_bridge?: boolean;
  _connect_delivery?: ConnectDeliveryStatus;
  _connect_cancellation?: ConnectDeliveryStatus;
  _web_model_delivery_status?: WebModelDeliveryStatusPayload;
};

export type HeadlessStreamEvent = {
  id?: string;
  ts?: string;
  group_id?: string;
  actor_id?: string;
  type?: string;
  data?: Record<string, unknown>;
  /** Browser receipt time for live increments only; restored history has no timestamp. */
  _receivedAt?: number;
};

export type LedgerEventStatusPayload = {
  read_status?: Record<string, boolean>;
  obligation_status?: Record<string, ObligationStatus>;
  user_request?: UserReplyRequestStatus;
  retired_bridge?: boolean;
  connect_delivery?: ConnectDeliveryStatus;
  connect_cancellation?: ConnectDeliveryStatus;
  web_model_delivery_status?: WebModelDeliveryStatusPayload;
};

export type WebModelDeliveryStatusPayload = {
  state?: "submitting" | "submitted" | "bound" | "pending" | "ambiguous" | "failed" | string;
  actor_id?: string;
  delivery_id?: string;
  updated_at?: string;
  detail?: string;
  /** Machine-readable browser evidence, such as `composer_occupied`, when the record has it. */
  submission_evidence?: string;
  /** On an unverified batch that the member's delivery target has since resolved or moved past:
   *  it stays unverified, with nothing left to check and resume. */
  recovery_closed?: boolean;
};
