import type { RefObject } from "react";
import type { ContextModalFetch } from "../../features/contextModal/contextRead";
import type { CodexVoiceShellState } from "../../features/codexVoice/useCodexVoiceShell";
import type { CreatedNativeActorNavigation } from "../../hooks/useAppTabState";
import type { GroupControl } from "../../utils/groupControls";
import type { useGroupStore, useModalStore } from "../../stores";
import type { Actor, ConnectDeliveryStatus, LedgerEvent, TextScale, Theme } from "../../types";

type ModalStoreSnapshot = ReturnType<typeof useModalStore.getState>;
type GroupStoreSnapshot = ReturnType<typeof useGroupStore.getState>;

export type ModalKey = keyof ModalStoreSnapshot["modals"];
export type ActorEditorSection = ModalStoreSnapshot["editingActorSection"];
export type PresentationViewerState = NonNullable<ModalStoreSnapshot["presentationViewer"]>;
export type PresentationPinState = NonNullable<ModalStoreSnapshot["presentationPin"]>;
export type RuntimeDetectionStatus = GroupStoreSnapshot["runtimeDetectionStatus"];
export type OpenChatWindowFn = GroupStoreSnapshot["openChatWindow"];

export interface AppModalsProps {
  codexVoice: CodexVoiceShellState;
  /** The app header shows the realtime voice key, so narrow phones list Presentation in ⋮. */
  voiceHeaderKey?: boolean;
  isDark: boolean;
  theme: Theme;
  textScale: TextScale;
  readOnly?: boolean;
  notificationsAllowed?: boolean;
  ccccHome: string;
  composerRef: RefObject<HTMLTextAreaElement | null>;
  onStartReply: (ev: LedgerEvent) => void;
  onThemeChange: (theme: Theme) => void;
  onTextScaleChange: (scale: TextScale) => void;
  onDeleteGroup: (groupId: string, afterConfirm?: () => void) => Promise<void>;
  onControlGroup?: (groupId: string, control: GroupControl) => void;
  onToggleActorEnabled?: (actor: Actor, isRunning?: boolean) => void;
  onRelaunchActor?: (actor: Actor) => void;
  onRemoveActor?: (actor: Actor) => void;
  fetchContext: ContextModalFetch;
  canManageGroups: boolean;
  /** This viewer may read the CCCC host: a confirmed administrator of the private Web. */
  hostStatusAllowed?: boolean;
  accountLabel?: string | null;
  onSelectGroup?: (groupId: string) => void;
  onOpenMember?: (groupId: string, actorId: string) => void;
  onNativeActorCreated?: (visit: CreatedNativeActorNavigation) => void;
}

export interface MessageMetaEntry {
  id: string;
  label?: string;
  cleared: boolean;
  deliveryState: string;
  deliveryReason?: string;
  deliveryReasonCode?: string;
  deliveryEvidence?: string;
  waitingReason?: string;
  read: boolean;
  replied: boolean;
  replyRequested: boolean;
  cancelled: boolean;
}

export interface AppModalMessageMeta {
  sourceEventId: string;
  toLabel: string;
  entries: MessageMetaEntry[];
  statusKind: "read" | "reply" | "delivery";
  messageMode: "mail" | "send" | "request_reply";
  remoteDelivery?: ConnectDeliveryStatus;
  canCancelReply: boolean;
}

export function sortPresentationSlotIds(slotIds: string[]): string[] {
  return [...slotIds].sort((left, right) => {
    const leftIndex = Number(String(left || "").replace("slot-", "")) || 0;
    const rightIndex = Number(String(right || "").replace("slot-", "")) || 0;
    return leftIndex - rightIndex;
  });
}

export function findChatMessageInLists(
  lists: ReadonlyArray<LedgerEvent[] | undefined>,
  eventId: string,
): LedgerEvent | null {
  if (!eventId) return null;
  for (const list of lists) {
    const hit = list?.find((x) => x.kind === "chat.message" && String(x.id || "") === eventId);
    if (hit) return hit;
  }
  return null;
}
