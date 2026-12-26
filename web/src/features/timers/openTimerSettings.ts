import { useGroupStore, useModalStore } from "../../stores";

/** A Group's timers are edited in its settings, which follow the selected Group. */
export function openTimerSettings(groupId: string) {
  const { selectedGroupId, setSelectedGroupId } = useGroupStore.getState();
  if (selectedGroupId !== groupId) setSelectedGroupId(groupId);
  useModalStore.getState().openSettingsTarget({ scope: "group", tab: "automation" });
}
