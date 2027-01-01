import type * as api from "../../../services/api";
import type {
  Actor,
  ActorAvatarBadge,
  ActorProfile,
  GroupDoc,
  RuntimeInfo,
  RuntimeMode,
  SupportedRuntime,
} from "../../../types";
import type { ActorSecretSaveChanges } from "../actorSecretManagerModel";
import type { ConfirmActorSave } from "./useActorSaveConfirmation";

// Centered with equal breathing room above and below: the frame already pads
// the viewport by 1rem on each side, so this leaves clear margin top and bottom.
export const ACTOR_MODAL_PANEL_CLASS =
  "w-full h-full sm:h-auto sm:w-[min(100vw-2rem,39rem)] sm:max-w-[39rem] sm:max-h-[calc(100dvh-4rem)]";

// Right slide-over drawer panel for editing an existing member without obscuring the full chat.
export const ACTOR_DRAWER_PANEL_CLASS = "w-full h-full sm:w-[min(100vw,28rem)] sm:max-w-[28rem]";

// Adding an Agent keeps one height for every tab, so switching between managed, Web Model,
// existing sessions and advanced settings never resizes and re-centres the dialog under the
// pointer. The notes field and the session list absorb the spare room.
export const ACTOR_MODAL_CREATE_PANEL_CLASS =
  "w-full h-full sm:h-auto sm:w-[min(100vw-2rem,39rem)] sm:max-w-[39rem] sm:max-h-[calc(100dvh-4rem)]";

export type ConfigMode = "custom" | "profile";
export type AdvancedTabId = "launch" | "capabilities" | "profile";

export interface EditActorSavePayload {
  mode: ConfigMode;
  runtimeMode?: RuntimeMode;
  acpPluginId?: string;
  setVars: Record<string, string>;
  unsetKeys: string[];
  clear: boolean;
  capabilityAutoload: string[];
  defaultScopeKey?: string;
  profileId?: string;
  /** 选中的备用 Runtime Profile 复合键；空串表示清除备用配置。 */
  fallbackProfileKey?: string;
  convertToCustom?: boolean;
  grokBotUrl?: string;
  // A later notes/binding/restart failure must not replay committed secret edits.
  onSecretsSaved?: (keys: string[]) => void;
  runtimeSwitch?: { start: boolean };
}

export interface SaveActorProfileResult {
  profileId?: string;
  profileName?: string;
  useNow?: boolean;
}

export interface ActorConfigBaseProps {
  isOpen: boolean;
  isDark: boolean;
  busy: string;
  runtimes: RuntimeInfo[];
  actorProfiles: ActorProfile[];
  actorProfilesBusy: boolean;
  actorProfilesError?: string;
  groupId?: string;
  scopes?: GroupDoc["scopes"];
  activeScopeKey?: string;
  onScopeAttached?: (groupId: string, scope: api.AttachScopeResult["scope"]) => void;
  onRequestActorProfiles?: () => Promise<void> | void;
  onSaveAsProfile: (
    secrets?: ActorSecretSaveChanges,
    runtimeMode?: RuntimeMode,
    options?: { savedActor?: boolean },
  ) => Promise<SaveActorProfileResult | void> | void;
  onCancel: () => void;
}

export interface EditActorConfigProps extends ActorConfigBaseProps {
  confirmSave: ConfirmActorSave;
  mode: "edit";
  initialSection?: "chatgpt" | "fallback_replace" | null;
  groupId: string;
  actorId: string;
  groupRole?: "foreman" | "peer" | string;
  avatarUrl?: string | null;
  avatarBadge?: ActorAvatarBadge | null;
  hasCustomAvatar?: boolean;
  isRunning: boolean;
  savedRuntime: string;
  savedActor?: Actor;
  savedActorNotes?: string;
  runtime: SupportedRuntime;
  onChangeRuntime: (runtime: SupportedRuntime) => void;
  command: string;
  onChangeCommand: (command: string) => void;
  title: string;
  onChangeTitle: (title: string) => void;
  actorNotes: string;
  onChangeActorNotes: (value: string) => void;
  actorNotesBusy?: boolean;
  actorNotesError?: boolean;
  onRetryActorNotes?: () => void;
  capabilityAutoloadText: string;
  onChangeCapabilityAutoloadText: (value: string) => void;
  onSave: (payload: EditActorSavePayload) => Promise<void>;
  onSaveAndRestart: (payload: EditActorSavePayload) => Promise<void>;
  onSaveBasics?: () => Promise<void>;
  /** Makes this member the Foreman. Offered for a saved peer only. */
  onSetForeman?: () => Promise<void>;
  /** Why the Foreman cannot be changed now; the key stays visible with this hover tip. */
  setForemanBlockedReason?: string;
  linkedProfileId?: string;
  linkedProfileScope?: "global" | "user";
  linkedProfileOwner?: string;
  onAvatarChanged?: (updated: Actor, previous?: Actor) => Promise<boolean | void>;
  /** Existing member lifecycle shortcuts surfaced at the top of the right drawer. */
  onToggleEnabled?: () => void;
  onRelaunch?: () => void;
  onRemove?: () => void;
  inlineNotice?: string;
}

export interface CreateActorConfigProps extends ActorConfigBaseProps {
  mode: "create";
  /** This instance's name in a shared Group. */
  sharedHandle?: string;
  initialExistingSessions?: boolean;
  hasForeman: boolean;
  suggestedActorId: string;
  actorId: string;
  onChangeActorId: (id: string) => void;
  role: "peer" | "foreman";
  onChangeRole: (role: "peer" | "foreman") => void;
  useProfile: boolean;
  onChangeUseProfile: (value: boolean) => void;
  profileId: string;
  onChangeProfileId: (id: string) => void;
  runtime: SupportedRuntime;
  onChangeRuntime: (runtime: SupportedRuntime) => void;
  command: string;
  onChangeCommand: (command: string) => void;
  useDefaultCommand: boolean;
  onChangeUseDefaultCommand: (value: boolean) => void;
  secretsSetText: string;
  onChangeSecretsSetText: (value: string) => void;
  capabilityAutoloadText: string;
  onChangeCapabilityAutoloadText: (value: string) => void;
  actorNotes: string;
  onChangeActorNotes: (value: string) => void;
  error: string;
  onChangeError: (message: string) => void;
  canSubmit: boolean;
  submitDisabledReason: string;
  onCreate: (
    avatarFile?: File | null,
    runtimeMode?: RuntimeMode,
    defaultScopeKey?: string,
    environment?: ActorSecretSaveChanges,
    avatarBadge?: ActorAvatarBadge | null,
    fallbackProfileKey?: string,
    acpPluginId?: string,
  ) => Promise<boolean> | boolean;
  onSelectGroup?: (groupId: string) => void;
}

export type ActorConfigModalProps = EditActorConfigProps | CreateActorConfigProps;

/** Runtime-specific placeholder hints for secret environment variables */
export const SECRETS_PLACEHOLDER: Record<string, { set: string; unset: string }> = {
  claude: {
    set: 'ANTHROPIC_AUTH_TOKEN="..."\nANTHROPIC_BASE_URL="..."',
    unset: "ANTHROPIC_AUTH_TOKEN\nANTHROPIC_BASE_URL",
  },
  cline: {
    set: "# Configure Cline providers with `cline auth` or Cline configuration.",
    unset: "",
  },
  codex: {
    set: "# Configure OpenAI-compatible Codex providers with Codex config or command -c overrides.",
    unset: "",
  },
  copilot: {
    set: "# Configure GitHub Copilot CLI auth with `copilot` before starting this actor.",
    unset: "",
  },
  devin: { set: "# Configure Devin auth and providers through Devin CLI setup.", unset: "" },
  kiro: {
    set: "# Configure Kiro auth with kiro-cli login and providers through Kiro CLI setup.",
    unset: "",
  },
  kilo: {
    set: "# Configure Kilo Code CLI auth with `kilo` and `/connect` before starting this actor.",
    unset: "",
  },
  antigravity: {
    set: "# Configure Antigravity CLI auth with `agy` before starting this actor.",
    unset: "",
  },
  grok: {
    set: "# Configure Grok providers and auth through Grok config or environment variables.",
    unset: "",
  },
  hermes: {
    set: "# Configure Hermes providers, OAuth, and tools in your Hermes profile.",
    unset: "",
  },
  opencode: {
    set: "# Configure OpenCode providers and auth through OpenCode config or environment variables.",
    unset: "",
  },
};

export const DEFAULT_SECRETS_PLACEHOLDER = {
  set: 'ANTHROPIC_AUTH_TOKEN="..."\nANTHROPIC_BASE_URL="..."',
  unset: "ANTHROPIC_AUTH_TOKEN\nANTHROPIC_BASE_URL",
};
