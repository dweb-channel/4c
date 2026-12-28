import { useTranslation } from "react-i18next";
import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { DirItem, DirSuggestion } from "../../types";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useChatObscuringViewOnPhone } from "../../hooks/useChatObscuringView";
import { ArrowDownIcon, DownloadIcon, FileIcon, FolderIcon, HomeIcon } from "../Icons";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { CreateGroupDirectoryBrowser } from "./CreateGroupDirectoryBrowser";
import {
  directoryNameFromPath,
  driveSuggestions,
  suggestionLabelKey,
} from "./createGroupDirectoryModel";
import { ModalFrame } from "./ModalFrame";
import { ActorConfigTabs } from "./ActorConfigTabs";
import { LocalSessionsPicker } from "../../features/localSessions/LocalSessionsPicker";
import { JoinSharedGroupForm } from "../../features/sharedGroups/JoinSharedGroupForm";
import { useGroupStore, useUIStore } from "../../stores";
import { revealMessageConversation } from "../../stores/chatMessageNavigation";

export interface CreateGroupModalProps {
  isOpen: boolean;
  initialTab?: "blank" | "join";
  isDark: boolean;
  busy: string;

  dirSuggestions: DirSuggestion[];
  dirItems: DirItem[];
  currentDir: string;
  parentDir: string | null;
  showDirBrowser: boolean;

  createGroupPath: string;
  setCreateGroupPath: (path: string) => void;
  createGroupName: string;
  setCreateGroupName: (name: string) => void;

  dirBrowseError?: string;
  dirCreateError?: string;
  onClearDirCreateError?: () => void;
  onRetryDir?: () => void;
  creatingDirectory: boolean;
  onFetchDirContents: (path: string) => void;
  onCreateDirectory: (parent: string, name: string) => Promise<boolean>;
  onCreateGroup: () => void;
  onSelectGroup?: (id: string) => void;
  onClose: () => void;
  onCancelAndReset: () => void;
}

export function CreateGroupModal({
  isOpen,
  initialTab = "blank",
  isDark,
  busy,
  dirSuggestions,
  dirItems,
  currentDir,
  parentDir,
  showDirBrowser,
  createGroupPath,
  setCreateGroupPath,
  createGroupName,
  setCreateGroupName,
  dirBrowseError,
  dirCreateError,
  onClearDirCreateError,
  onRetryDir,
  creatingDirectory,
  onFetchDirContents,
  onCreateDirectory,
  onCreateGroup,
  onSelectGroup,
  onClose,
  onCancelAndReset,
}: CreateGroupModalProps) {
  const { t } = useTranslation("modals");
  const pathInputId = useId();
  const groupNameInputId = useId();
  const [selectedTab, setSelectedTab] = useState<string | null>(null);
  const [joinVisited, setJoinVisited] = useState(initialTab === "join");
  const [existingBusy, setExistingBusy] = useState(false);
  const [pairing, setPairing] = useState(false);
  const isAdmin = useUIStore((state) => state.isWebAdmin === true && !state.webReadOnly);
  const canSelectGroup = isAdmin && Boolean(onSelectGroup);
  const creating = busy === "create" || creatingDirectory;
  const entryDisabledReason = !canSelectGroup
    ? t("actors:runtimeSwitch.notAdmin")
    : creating
      ? t("createGroup.creating")
      : undefined;
  const entryTab = selectedTab ?? initialTab;
  const activeTab = canSelectGroup && !creating ? entryTab : "blank";
  const existingActive = activeTab === "existing";
  const joinActive = activeTab === "join";
  const modalTitle = t(joinActive ? "joinShared.tab" : "createGroup.title");
  const modalSubtitle = t(
    joinActive
      ? "joinShared.intro"
      : existingActive
        ? "createGroup.subtitleExisting"
        : "createGroup.subtitle",
  );
  const switchingDisabledReason =
    existingActive && existingBusy ? t("createGroup.creating") : undefined;
  useEffect(() => {
    if (!isOpen) {
      setSelectedTab(null);
      setJoinVisited(false);
      setExistingBusy(false);
      setPairing(false);
    } else if (joinActive) {
      setJoinVisited(true);
    }
  }, [isOpen, joinActive]);
  useChatObscuringViewOnPhone(isOpen);
  const pathInputRef = useRef<HTMLInputElement>(null);
  // 直达 join 标签时 pathInputRef 位于隐藏面板，不传入以免 focus() 失效导致焦点留在下层，
  // 同时让 useModalA11y 聚焦弹窗内首个按钮，避免在触屏设备上强弹软键盘。
  const initialFocusRef = initialTab === "blank" ? pathInputRef : undefined;
  const { modalRef } = useModalA11y(isOpen, onCancelAndReset, { initialFocusRef });
  if (!isOpen) return null;

  // By the kind the server sends, not the name: the name of home and the current folder is
  // translated for display.
  const renderDirSuggestionIcon = (suggestion: DirSuggestion) => {
    const iconClassName = "h-3.5 w-3.5";
    switch (suggestion.icon) {
      case "home":
        return <HomeIcon className={iconClassName} />;
      case "download":
        return <DownloadIcon className={iconClassName} />;
      case "document":
        return <FileIcon className={iconClassName} />;
      case "current":
        return <ArrowDownIcon className={iconClassName} />;
      default:
        return <FolderIcon className={iconClassName} />;
    }
  };
  const suggestionLabel = (suggestion: DirSuggestion) => {
    const key = suggestionLabelKey(suggestion);
    return key ? t(key) : suggestion.name;
  };
  // 允许在「空白开始」的两个输入框内直接按 Enter 提交，避开输入法合成态。
  const handleBlankKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (
      event.key !== "Enter" ||
      event.nativeEvent.isComposing ||
      !createGroupPath.trim() ||
      creating
    ) {
      return;
    }
    event.preventDefault();
    onCreateGroup();
  };

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={onCancelAndReset}
      titleId="create-group-title"
      title={
        <div>
          <h2 className="text-[1.0625rem] font-semibold tracking-tight text-[var(--color-text-primary)]">
            {modalTitle}
          </h2>
          <div className="mt-0.5 text-[13px] text-[var(--color-text-tertiary)]">
            {modalSubtitle}
          </div>
        </div>
      }
      closeAriaLabel={t("common:close")}
      headerClassName="!border-b-0 !pb-3"
      panelClassName={`create-group-modal w-full h-full overflow-hidden sm:max-h-[calc(100vh-4rem)] ${existingActive ? "sm:h-[calc(100vh-4rem)] sm:w-[min(100vw-2rem,72rem)] sm:max-w-[72rem]" : "sm:h-auto sm:max-w-[33rem]"}`}
      modalRef={modalRef}
      footerActions={
        activeTab === "blank" ? (
          <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
            <Button
              type="button"
              variant="ghost"
              className="h-9 w-full rounded-[9px] px-4 text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] sm:w-auto"
              onClick={onCancelAndReset}
            >
              {t("common:cancel")}
            </Button>
            <Button
              type="button"
              className="h-9 w-full rounded-[9px] px-4 font-medium shadow-none disabled:bg-[var(--glass-tab-bg)] disabled:text-[var(--color-text-muted)] disabled:opacity-100 sm:w-auto"
              onClick={onCreateGroup}
              disabled={!createGroupPath.trim() || creating}
            >
              {busy === "create" ? t("createGroup.creating") : t("createGroup.createGroup")}
            </Button>
          </div>
        ) : undefined
      }
    >
      <ActorConfigTabs
        fill
        segmented
        hideTabs={existingActive && pairing}
        ariaLabel={modalTitle}
        activeId={activeTab}
        onChange={setSelectedTab}
        tabs={[
          {
            id: "blank",
            label: t("createGroup.blankStart"),
            disabledReason: switchingDisabledReason,
            panel: (
              <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 pt-4 pb-5 sm:px-6">
                <div>
                  <label
                    htmlFor={pathInputId}
                    className="mb-1.5 block text-xs font-medium text-[var(--color-text-secondary)]"
                  >
                    {t("createGroup.projectDirectory")}
                  </label>
                  <div className="flex items-center gap-2">
                    <Input
                      id={pathInputId}
                      className="h-10 flex-1 rounded-[10px] font-mono text-[13px]"
                      value={createGroupPath}
                      onChange={(e) => {
                        setCreateGroupPath(e.target.value);
                        const dirName = directoryNameFromPath(e.target.value);
                        // Follow the path while the name is still the one derived from the
                        // previous path; a name the user typed stays.
                        if (
                          !createGroupName ||
                          createGroupName === directoryNameFromPath(createGroupPath)
                        ) {
                          setCreateGroupName(dirName);
                        }
                      }}
                      onKeyDown={handleBlankKeyDown}
                      placeholder={t("createGroup.pathPlaceholder")}
                      ref={pathInputRef}
                    />
                    <Button
                      type="button"
                      variant="secondary"
                      className="h-10 shrink-0 rounded-[10px] px-3.5 text-[13px] font-medium shadow-none"
                      onClick={() => onFetchDirContents(createGroupPath || "~")}
                    >
                      {t("createGroup.browse")}
                    </Button>
                  </div>
                  {dirSuggestions.length > 0 && (
                    <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
                      {dirSuggestions.slice(0, 6).map((s) => {
                        const isPicked = createGroupPath.trim() === s.path;
                        return (
                          <button
                            key={s.path}
                            type="button"
                            title={s.path}
                            aria-pressed={isPicked}
                            className={`inline-flex max-w-full items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs transition-colors ${
                              isPicked
                                ? "border-[var(--preview-selected-border)] bg-[var(--preview-selected-bg)] font-medium text-[var(--color-text-primary)]"
                                : "border-transparent bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
                            }`}
                            onClick={() => {
                              setCreateGroupPath(s.path);
                              setCreateGroupName(directoryNameFromPath(s.path));
                              onFetchDirContents(s.path);
                            }}
                          >
                            <span className="shrink-0 opacity-75">
                              {renderDirSuggestionIcon(s)}
                            </span>
                            <span className="truncate">{suggestionLabel(s)}</span>
                          </button>
                        );
                      })}
                    </div>
                  )}
                  <div className="mt-2 text-xs text-[var(--color-text-tertiary)]">
                    {t("createGroup.pathAutoCreateHint")}
                  </div>
                </div>
                {showDirBrowser && (
                  <CreateGroupDirectoryBrowser
                    dirItems={dirItems}
                    currentDir={currentDir}
                    parentDir={parentDir}
                    driveLocations={driveSuggestions(dirSuggestions)}
                    error={dirBrowseError}
                    createError={dirCreateError}
                    onClearCreateError={onClearDirCreateError}
                    onRetry={onRetryDir}
                    creatingDirectory={creatingDirectory}
                    onSelect={(path, name) => {
                      setCreateGroupPath(path);
                      setCreateGroupName(name);
                    }}
                    onFetch={onFetchDirContents}
                    onCreateDirectory={onCreateDirectory}
                  />
                )}
                <div>
                  <label
                    htmlFor={groupNameInputId}
                    className="mb-1.5 block text-xs font-medium text-[var(--color-text-secondary)]"
                  >
                    {t("createGroup.groupName")}
                  </label>
                  <Input
                    id={groupNameInputId}
                    className="h-10 rounded-[10px]"
                    value={createGroupName}
                    onChange={(e) => setCreateGroupName(e.target.value)}
                    onKeyDown={handleBlankKeyDown}
                    placeholder={t("createGroup.groupNamePlaceholder")}
                  />
                </div>
              </div>
            ),
          },
          {
            id: "existing",
            label: t("createGroup.fromExistingSessions"),
            disabledReason: entryDisabledReason,
            panel:
              canSelectGroup && onSelectGroup ? (
                <LocalSessionsPicker
                  active={existingActive}
                  groupId={null}
                  isDark={isDark}
                  onClose={onCancelAndReset}
                  onSelectGroup={onSelectGroup}
                  onBusyChange={setExistingBusy}
                  onPairingChange={setPairing}
                />
              ) : null,
          },
          {
            id: "join",
            label: t("joinShared.tab"),
            disabledReason: entryDisabledReason ?? switchingDisabledReason,
            panel:
              (joinActive || joinVisited) && !creating && canSelectGroup && onSelectGroup ? (
                <div className="min-h-0 flex-1 overflow-y-auto px-5 pt-4 pb-5 sm:px-6">
                  <JoinSharedGroupForm
                    active={joinActive}
                    showIntro={false}
                    onCancel={onCancelAndReset}
                    onJoined={(groupId) => {
                      onSelectGroup(groupId);
                      revealMessageConversation(groupId, false);
                      onClose();
                      void useGroupStore.getState().refreshGroups();
                    }}
                  />
                </div>
              ) : null,
          },
        ]}
      />
    </ModalFrame>
  );
}
