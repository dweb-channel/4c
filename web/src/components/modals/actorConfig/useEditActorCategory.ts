import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  actorRuntimeCategory,
  type RuntimeCategory,
} from "../../../features/runtimeSwitch/runtimeCategory";
import type { Actor, RuntimeInfo, RuntimeMode, SupportedRuntime } from "../../../types";
import type { ConfigMode } from "./types";

/**
 * 编辑弹窗大类切换（Managed / Web Model / Native）状态与跨类草稿保存 Hook。
 */
export function useEditActorCategory({
  isOpen,
  groupId,
  actorId,
  savedRuntime,
  savedActor,
  runtimes,
  runtime,
  command,
  runtimeMode,
  editMode,
  linked,
  pendingConvertToCustom,
  attachProfileId,
  secretEditorOpen,
  onChangeRuntime,
  onChangeCommand,
  onChangeRuntimeMode,
  onChangeEditMode,
  onChangePendingConvertToCustom,
  onChangeAttachProfileId,
  onError,
}: {
  isOpen: boolean;
  groupId: string;
  actorId: string;
  savedRuntime: string;
  savedActor?: Actor;
  runtimes: RuntimeInfo[];
  runtime: SupportedRuntime;
  command: string;
  runtimeMode: RuntimeMode;
  editMode: ConfigMode;
  linked: boolean;
  pendingConvertToCustom: boolean;
  attachProfileId: string;
  secretEditorOpen: boolean;
  onChangeRuntime: (runtime: SupportedRuntime) => void;
  onChangeCommand: (command: string) => void;
  onChangeRuntimeMode: (mode: RuntimeMode) => void;
  onChangeEditMode: (mode: ConfigMode) => void;
  onChangePendingConvertToCustom: (pending: boolean) => void;
  onChangeAttachProfileId: (id: string) => void;
  onError: (message: string) => void;
}) {
  const { t } = useTranslation("actors");
  const currentCategory = actorRuntimeCategory(
    savedActor || { id: actorId, runtime: savedRuntime },
    runtimes,
  );
  const isNativeActor = currentCategory === "native";
  const [category, setCategory] = useState<RuntimeCategory>(currentCategory);
  const [nativeSwitchVisited, setNativeSwitchVisited] = useState(isNativeActor);
  const [managedSwitchVisited, setManagedSwitchVisited] = useState(false);
  const [webSwitchVisited, setWebSwitchVisited] = useState(false);
  const [sourceDirectory, setSourceDirectory] = useState("");
  const lastNonNativeCategory = useRef<"managed" | "web">(
    currentCategory === "web" ? "web" : "managed",
  );
  const categoryDrafts = useRef<
    Partial<
      Record<
        "managed" | "web",
        {
          runtime: SupportedRuntime;
          command: string;
          runtimeMode: RuntimeMode;
          editMode: ConfigMode;
          pendingConvertToCustom: boolean;
          attachProfileId: string;
        }
      >
    >
  >({});

  useEffect(() => {
    if (isOpen) {
      const current = actorRuntimeCategory(
        savedActor || { id: actorId, runtime: savedRuntime },
        runtimes,
      );
      setCategory(current);
      setNativeSwitchVisited(current === "native");
      setManagedSwitchVisited(false);
      setWebSwitchVisited(false);
      lastNonNativeCategory.current = current === "web" ? "web" : "managed";
      categoryDrafts.current = {};
      setSourceDirectory("");
    }
    // The category and its drafts belong to one editor visit.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [groupId, actorId, isOpen]);

  const changeCategory = (next: RuntimeCategory) => {
    if (next !== category && secretEditorOpen) {
      onError(t("secretEditorIncomplete"));
      return;
    }
    if (next === "native") setNativeSwitchVisited(true);
    if (isNativeActor && next === "managed") setManagedSwitchVisited(true);
    if (isNativeActor && next === "web") setWebSwitchVisited(true);
    // A native member's managed target is a separate switch draft. Do not
    // put it in the ordinary saved runtime fields.
    if (isNativeActor) {
      setCategory(next);
      return;
    }
    if (next === "native") {
      if (category !== "native") lastNonNativeCategory.current = category;
      setCategory(next);
      return;
    }
    const previous = category === "native" ? lastNonNativeCategory.current : category;
    if (previous !== next) {
      categoryDrafts.current[previous] = {
        runtime,
        command,
        runtimeMode,
        editMode,
        pendingConvertToCustom,
        attachProfileId,
      };
      const draft = categoryDrafts.current[next];
      if (draft) {
        onChangeRuntime(draft.runtime);
        onChangeCommand(draft.command);
        onChangeRuntimeMode(draft.runtimeMode);
        onChangeEditMode(draft.editMode);
        onChangePendingConvertToCustom(draft.pendingConvertToCustom);
        onChangeAttachProfileId(draft.attachProfileId);
      } else {
        const candidate = next === "web" ? "web_model" : "codex";
        if (linked) onChangePendingConvertToCustom(true);
        onChangeEditMode("custom");
        onChangeRuntime(candidate);
        if (next === "managed") {
          onChangeCommand(
            runtimes.find((item) => item.name === candidate)?.recommended_command || "",
          );
        }
      }
    }
    lastNonNativeCategory.current = next;
    setCategory(next);
  };

  return {
    currentCategory,
    isNativeActor,
    category,
    nativeSwitchVisited,
    managedSwitchVisited,
    webSwitchVisited,
    sourceDirectory,
    setSourceDirectory,
    changeCategory,
  };
}
