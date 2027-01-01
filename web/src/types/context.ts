import type { ActorRuntimeState, AgentState } from "./actors";

export type ReplyTarget = {
  eventId: string;
  by: string;
  text: string;
  /** A reply to a message Chet wrote goes back to Chet, which has no Mail. */
  toChet?: boolean;
  connectInstanceId?: string;
  /** Both sides of a local cross-Group conversation have their own message IDs. */
  crossGroup?: { groupId: string; to: string[]; direction: "incoming" | "outgoing" };
} | null;

export type TaskStep = {
  id: string;
  name: string;
  acceptance?: string | null;
  status?: string | null;
};

export type TaskStatus = "planned" | "active" | "done" | "archived" | string;

export type ChecklistStatus = "pending" | "in_progress" | "done" | string;

export type TaskWaitingOn = "none" | "user" | "actor" | "external" | string;

export type TaskChecklistItem = { id: string; text: string; status?: ChecklistStatus | null };

export type Task = {
  id: string;
  /** Daemon-owned revision used to protect edits against concurrent changes. */
  rev?: number;
  title?: string | null;
  outcome?: string | null;
  parent_id?: string | null;
  status?: TaskStatus | null;
  archived_from?: string | null;
  assignee?: string | null;
  assignee_inherited?: boolean;
  claimed_by?: string | null;
  priority?: string | null;
  blocked_by?: string[];
  /** Read-only dependencies not yet completed, including missing task IDs. */
  open_blocked_by?: string[];
  waiting_on?: TaskWaitingOn | null;
  handoff_to?: string | null;
  task_type?: string | null;
  notes?: string | null;
  created_at?: string | null;
  updated_at?: string | null;
  checklist?: TaskChecklistItem[];
  steps?: TaskStep[];
  current_step?: string | null;
  progress?: number | null;
  children?: Task[];
  source?: TaskSource | null;
};

// #region task-source
/** A task's link to an entry in the project's backlog file. */
export type BacklogSource = { kind?: "backlog"; scope_key: string; path: string; entry_id: string };
export type TrackerProvider = "github" | "jira";
export type TrackerSource = {
  kind: "tracker";
  provider: TrackerProvider;
  instance: string;
  key: string;
  url: string;
  title_at_import: string;
  synced_at: string;
};
export type TaskSource = BacklogSource | TrackerSource;
// #endregion task-source

export type BacklogProblem = { code: string; line: number; message: string };

export type BacklogTaskLink = {
  id: string;
  title: string;
  status: string;
  assignee?: string | null;
};

export type BacklogEntry = {
  /** Null until a write adds one; such an entry is addressed by its heading line. */
  id: string | null;
  title: string;
  line: number;
  /** The exact text after the heading line, as the file holds it. */
  body: string;
  problems: BacklogProblem[];
  tasks: BacklogTaskLink[];
};

export type BacklogSection = {
  /** Empty for the text before the first section heading. */
  name: string;
  line: number;
  closed: boolean;
  entries: BacklogEntry[];
};

export type BacklogSnapshot = {
  configured: boolean;
  scope_key: string;
  scope_url: string;
  path: string;
  exists: boolean;
  sha256: string;
  git: { repository: boolean; tracked: boolean; ignored: boolean } | null;
  problems: BacklogProblem[];
  sections: BacklogSection[];
};

export type BacklogWriteResult = BacklogSnapshot & {
  entry_id?: string;
  task_id?: string;
  reused?: boolean;
};

export type CoordinationBrief = {
  objective?: string | null;
  current_focus?: string | null;
  constraints?: string[];
  project_brief?: string | null;
  project_brief_stale?: boolean;
  updated_by?: string | null;
  updated_at?: string | null;
};

export type GroupTasksSummary = {
  total: number;
  done: number;
  active: number;
  planned: number;
  archived?: number;
  root_count?: number;
};

export type TaskBoardEntry = string | Partial<Task>;

export type PresentationCardType = "markdown" | "table" | "image" | "pdf" | "file" | "web_preview";

export type PresentationTableData = { columns: string[]; rows: string[][] };

export type PresentationContent = {
  mode?: "inline" | "reference" | "workspace_link";
  markdown?: string | null;
  table?: PresentationTableData | null;
  url?: string | null;
  blob_rel_path?: string | null;
  workspace_rel_path?: string | null;
  mime_type?: string | null;
  file_name?: string | null;
};

export type PresentationCard = {
  slot_id: string;
  title: string;
  card_type: PresentationCardType;
  published_by: string;
  published_at: string;
  source_label?: string;
  source_ref?: string;
  summary?: string;
  content: PresentationContent;
};

export type PresentationSlot = { slot_id: string; index: number; card?: PresentationCard | null };

export type GroupPresentation = {
  v: number;
  updated_at?: string;
  highlight_slot_id?: string;
  slots: PresentationSlot[];
};

export type PresentationBrowserSurfaceState = {
  active: boolean;
  state: string;
  message?: string | null;
  error?: { code?: string | null; message?: string | null } | null;
  strategy?: string | null;
  url?: string | null;
  /** Address used to create this shared session; `url` changes as someone navigates it. */
  initial_url?: string | null;
  width?: number;
  height?: number;
  started_at?: string | null;
  updated_at?: string | null;
  last_frame_seq?: number;
  last_frame_at?: string | null;
  controller_attached?: boolean;
  metadata?: {
    display?: string | null;
    display_owned?: boolean;
    display_owner?: string | null;
    adopted?: boolean;
  } | null;
  viewer?: {
    kind?: string | null;
    vnc?: { available?: boolean; error?: string | null; started_at?: string | null } | null;
  } | null;
};

export type ContextAttention = {
  blocked?: number | TaskBoardEntry[];
  waiting_user?: number | TaskBoardEntry[];
  pending_handoffs?: number | TaskBoardEntry[];
};

export type ContextBoard = {
  planned?: TaskBoardEntry[];
  active?: TaskBoardEntry[];
  done?: TaskBoardEntry[];
  archived?: TaskBoardEntry[];
};

export type ContextDetailLevel = "overview" | "summary" | "full";
export type GroupContext = {
  version?: string;
  tasks_version?: string;
  coordination?: { brief?: CoordinationBrief | null; tasks?: Task[] };
  agent_states?: AgentState[];
  actors_runtime?: ActorRuntimeState[];
  attention?: ContextAttention | null;
  board?: ContextBoard | null;
  tasks_summary?: GroupTasksSummary;
  meta?: { project_status?: string | null; [key: string]: unknown };
};

export type AgentsMdInfo = {
  exists: boolean;
  path?: string | null;
  content?: string | null;
  error?: string | null;
};

export type GroupSettings = {
  default_send_to: "foreman" | "broadcast";
  mail_notice_after_seconds: number;
  mail_notice_idle_after_seconds: number;
  reply_notice_after_seconds: number;

  terminal_transcript_visibility: "off" | "foreman" | "all";
};

export type DirItem = { name: string; path: string; is_dir: boolean };
export type DirSuggestion = { name: string; path: string; icon: string };
export type PresentationWorkspaceItem = {
  name: string;
  path: string;
  is_dir: boolean;
  mime_type?: string | null;
};
export type PresentationWorkspaceListing = {
  root_path: string;
  path: string;
  parent: string | null;
  items: PresentationWorkspaceItem[];
};

// Runtime configuration (all built-in runtimes plus declarative `acp_plugin` slot)
