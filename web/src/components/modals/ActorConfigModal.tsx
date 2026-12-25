import { CreateActorConfigModal } from "./actorConfig/CreateActorConfigModal";
import { EditActorConfigModal } from "./actorConfig/EditActorConfigModal";
import type { ActorConfigModalProps } from "./actorConfig/types";

export type {
  ActorConfigModalProps,
  CreateActorConfigProps,
  EditActorConfigProps,
  EditActorSavePayload,
  SaveActorProfileResult,
} from "./actorConfig/types";

export function ActorConfigModal(props: ActorConfigModalProps) {
  if (props.mode === "create") {
    return <CreateActorConfigModal {...props} />;
  }
  return <EditActorConfigModal {...props} />;
}
