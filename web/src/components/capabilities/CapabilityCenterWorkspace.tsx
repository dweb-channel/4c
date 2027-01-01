import { useCallback, useEffect, useMemo, useState } from "react";
import {
  BookOpen,
  Boxes,
  ChevronLeft,
  ListChecks,
  RefreshCcw,
  Search,
  SlidersHorizontal,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";

import { useDebouncedValue } from "../../hooks/useDebouncedValue";
import { useModalA11y } from "../../hooks/useModalA11y";
import { normalizeLanguageCode } from "../../i18n/languages";
import * as api from "../../services/api";
import { publishCapabilityChanged } from "../../utils/capabilityEvents";
import { SettingsNotice } from "../modals/settings/SettingsKit";
import { Button } from "../ui/button";
import { SegmentedChoice } from "../ui/segmented-choice";
import { UnderlineTabs } from "../ui/underline-tabs";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "../ui/dialog";
import type { CapabilityOverviewItem, CapabilitySourceState } from "../../types";
import { CapabilityRecommendedView } from "./CapabilityRecommendedView";
import { SourcesSummary, SourcesView } from "./CapabilitySourcesView";
import {
  RECOMMENDATION_SOURCE_ID,
  firstRecommendation,
  isReleaseRecommendation,
  recommendationCount,
  recommendationRows,
} from "./recommendationModel";
import {
  capabilityCenterDisplayName,
  capabilityCenterEnabledIds,
  capabilityCenterFilterItemsForSystemVisibility,
  capabilityCenterFrameClass,
  capabilityCenterHiddenIds,
  capabilityCenterIsBlocked,
  capabilityCenterNeedsSetup,
  capabilityCenterPageRange,
  capabilityCenterPaginationMode,
  capabilityCenterRemovalAction,
  capabilityCenterRootClass,
  capabilityCenterSourceRemovalAction,
  capabilityCenterTurnOff,
  CAPABILITY_CENTER_DEFAULT_PAGE_SIZE,
  filterCapabilityCenterItems,
  filterCapabilityCenterRemovedItems,
  mergeCapabilityCenterStickyItems,
  normalizeCapabilityCenterPagination,
  summarizeCapabilityCenter,
  type CapabilityCenterSection,
  type CapabilityCenterStateFilter,
  type CapabilityCenterTypeFilter,
} from "./capabilityCenterModel";
import {
  canManageSlashCommandVisibility,
  isCapabilityHiddenFromSlashCommands,
} from "../modals/settings/capabilityManagementModel";
import { useCapabilityCenterData } from "./useCapabilityCenterData";
import { LcdIcon } from "../Icons";
import type { LcdGlyphName } from "../LcdGlyph";
import { Stat, TooltipIconButton } from "./CapabilityBadges";
import { CapabilityDetails, RecommendationMembers } from "./CapabilityDetails";
import { CapabilityPaginationBar, CapabilityTable } from "./CapabilityTable";

export { RecommendationMembers };

interface CapabilityCenterWorkspaceProps {
  isOpen: boolean;
  onClose?: () => void;
  groupId?: string;
  isDark?: boolean;
}

const stateFilters: Array<{ id: CapabilityCenterStateFilter; label: string }> = [
  { id: "all", label: "All states" },
  { id: "enabled", label: "Enabled" },
  { id: "slash_visible", label: "/ visible" },
  { id: "slash_hidden", label: "/ hidden" },
  { id: "blocked", label: "Blocked" },
  { id: "needs_setup", label: "Needs setup" },
];

const typeFilters: Array<{ id: CapabilityCenterTypeFilter; label: string }> = [
  { id: "all", label: "All" },
  { id: "skill", label: "Skills" },
  { id: "mcp", label: "MCP" },
  { id: "pack", label: "Packs" },
];

const CAPABILITY_CENTER_QUERY_DEBOUNCE_MS = 200;

/** Update failures the user can act on, said in their language. */
const UPDATE_ERROR_CODES: ReadonlySet<string> = new Set([
  "capability_not_installed",
  "capability_recipe_conflict",
  "capability_update_unsupported",
]);

export type UpdateOutcome = { capabilityId: string; state: string };

function restoreLibraryRowFocus(capabilityId: string) {
  requestAnimationFrame(() => {
    const rows = Array.from(
      document.querySelectorAll<HTMLElement>("[data-capability-row-id]"),
    ).filter((row) => row.dataset.capabilityRowId === capabilityId);
    const visible = rows.find((row) => row.getClientRects().length > 0);
    (visible || rows[0])?.focus();
  });
}

type CapabilityCenterConfirmDialogState = {
  title: string;
  description: string;
  confirmLabel: string;
  tone?: "default" | "destructive";
  onConfirm: () => Promise<void> | void;
};

const sectionItems: Array<{
  id: CapabilityCenterSection;
  icon: typeof BookOpen;
  glyph: LcdGlyphName;
  label: string;
  hint: string;
}> = [
  {
    id: "recommended",
    icon: ListChecks,
    glyph: "list-checks",
    label: "Recommended",
    hint: "Grouped by the work members do",
  },
  { id: "library", icon: BookOpen, glyph: "book-open", label: "Library", hint: "All capabilities" },
  { id: "sources", icon: Boxes, glyph: "package", label: "Sources", hint: "Capability origins" },
];

export function CapabilityCenterWorkspace({
  isOpen,
  onClose,
  groupId = "",
  isDark: _isDark,
}: CapabilityCenterWorkspaceProps) {
  const { t, i18n } = useTranslation("settings");
  // Escape closes only the top layer: a confirmation first, then the center, then the panel below.
  const closeCenter = useCallback(() => onClose?.(), [onClose]);
  const { modalRef } = useModalA11y(isOpen, closeCenter);
  const locale = normalizeLanguageCode(i18n.resolvedLanguage || i18n.language);
  const [section, setSection] = useState<CapabilityCenterSection>("recommended");
  // The recommendations keep their own selection; on a narrow screen a pick opens its detail.
  const [recommendedId, setRecommendedId] = useState("");
  const [recommendedDetailOpen, setRecommendedDetailOpen] = useState(false);
  const [groupTitle, setGroupTitle] = useState("");
  const [query, setQuery] = useState("");
  const debouncedQuery = useDebouncedValue(query.trim(), CAPABILITY_CENTER_QUERY_DEBOUNCE_MS);
  const [stateFilter, setStateFilter] = useState<CapabilityCenterStateFilter>("all");
  const [typeFilter, setTypeFilter] = useState<CapabilityCenterTypeFilter>("all");
  const [libraryDetailOpen, setLibraryDetailOpen] = useState(false);
  const [libraryDetailId, setLibraryDetailId] = useState("");
  const [showSystem, setShowSystem] = useState(false);
  const [stickyItems, setStickyItems] = useState<CapabilityOverviewItem[]>([]);
  const [removedCapabilityIds, setRemovedCapabilityIds] = useState<Set<string>>(() => new Set());
  const [pageIndex, setPageIndex] = useState(0);
  const [pageSize, setPageSize] = useState(CAPABILITY_CENTER_DEFAULT_PAGE_SIZE);
  const [busyKey, setBusyKey] = useState("");
  // What the last update did, said under that capability until another update.
  const [updateOutcome, setUpdateOutcome] = useState<UpdateOutcome | null>(null);
  const [mobileControlsOpen, setMobileControlsOpen] = useState(false);
  const [confirmDialog, setConfirmDialog] = useState<CapabilityCenterConfirmDialogState | null>(
    null,
  );
  const localizedSections = useMemo(
    () =>
      sectionItems.map((item) => ({
        ...item,
        label: t(`capabilityCenter.sections.${item.id}.label`),
        hint: t(`capabilityCenter.sections.${item.id}.hint`),
      })),
    [t],
  );
  const localizedStateFilters = useMemo(
    () =>
      stateFilters.map((item) => ({
        ...item,
        label: t(`capabilityCenter.stateOptions.${item.id}`),
      })),
    [t],
  );

  const localizedTypeFilters = useMemo(
    () =>
      typeFilters.map((item) => ({ ...item, label: t(`capabilityCenter.typeOptions.${item.id}`) })),
    [t],
  );

  const listSection = section === "library";
  const scopedStateFilter = listSection ? stateFilter : "all";
  const scopedTypeFilter = listSection ? typeFilter : "all";
  const paginationMode = useMemo(
    () => capabilityCenterPaginationMode({ section, stateFilter: scopedStateFilter }),
    [section, scopedStateFilter],
  );
  const clientPagination = paginationMode === "client";
  const {
    domains,
    error: err,
    hasMore,
    items,
    loadState,
    loading,
    matchedQuery,
    refresh,
    selectedId,
    setError: setErr,
    setSelectedId,
    sources,
    state,
    summaryStats,
    totalCount,
  } = useCapabilityCenterData({
    clientPagination,
    failedLoadMessage: t("capabilityCenter.failedLoad"),
    failedStateMessage: t("capabilityCenter.failedLoadState"),
    groupId,
    isOpen,
    locale,
    pageIndex,
    pageSize,
    query: listSection ? debouncedQuery : "",
    sourceId: section === "recommended" ? RECOMMENDATION_SOURCE_ID : undefined,
    stateFilter: scopedStateFilter,
    typeFilter: scopedTypeFilter,
  });
  const recommendedRows = useMemo(
    () => (section === "recommended" ? recommendationRows(items, domains) : []),
    [domains, items, section],
  );
  const attentionItems = useMemo(
    () =>
      section === "recommended"
        ? items.filter(
            (item) =>
              isReleaseRecommendation(item) &&
              capabilityCenterNeedsSetup(item) &&
              !capabilityCenterIsBlocked(item),
          )
        : [],
    [items, section],
  );
  const recommendedSelected = useMemo(() => {
    if (section !== "recommended") return null;
    const id = items.some((item) => item.capability_id === recommendedId)
      ? recommendedId
      : firstRecommendation(recommendedRows);
    return items.find((item) => item.capability_id === id) || null;
  }, [items, recommendedId, recommendedRows, section]);

  useEffect(() => {
    setRecommendedDetailOpen(false);
    setLibraryDetailOpen(false);
  }, [section]);

  // The page names the Group its Group-scoped actions apply to.
  useEffect(() => {
    const gid = String(groupId || "").trim();
    setGroupTitle("");
    if (!isOpen || !gid) return;
    let current = true;
    void api.fetchGroup(gid).then((response) => {
      if (current && response.ok) setGroupTitle(String(response.result.group?.title || "").trim());
    });
    return () => {
      current = false;
    };
  }, [groupId, isOpen]);
  const hiddenIds = useMemo(() => capabilityCenterHiddenIds(state), [state]);
  const loadedStats = useMemo(() => summarizeCapabilityCenter(items, state), [items, state]);
  // The daemon counts kinds and enabled entries over the whole query, so every card
  // keeps the same scope on every page.
  const stats = useMemo(
    () => (summaryStats ? { ...summaryStats, slashHidden: loadedStats.slashHidden } : loadedStats),
    [loadedStats, summaryStats],
  );
  const filteredItems = useMemo(
    () =>
      filterCapabilityCenterRemovedItems(
        filterCapabilityCenterItems(items, {
          query,
          matchedQuery,
          typeFilter: scopedTypeFilter,
          stateFilter: scopedStateFilter,
          state,
        }),
        removedCapabilityIds,
      ),
    [items, matchedQuery, query, removedCapabilityIds, scopedStateFilter, scopedTypeFilter, state],
  );
  const baseMatchingItems = useMemo(
    () =>
      capabilityCenterFilterItemsForSystemVisibility(filteredItems, {
        showSystem,
        query,
        matchedQuery,
        state,
      }),
    [filteredItems, matchedQuery, query, showSystem, state],
  );
  const stickyMatchingItems = useMemo(
    () =>
      capabilityCenterFilterItemsForSystemVisibility(
        filterCapabilityCenterItems(stickyItems, {
          query,
          matchedQuery,
          typeFilter: scopedTypeFilter,
          stateFilter: "all",
          state,
        }),
        { showSystem, query, matchedQuery, state },
      ),
    [matchedQuery, query, scopedTypeFilter, showSystem, state, stickyItems],
  );
  const matchingItems = useMemo(
    () => mergeCapabilityCenterStickyItems(baseMatchingItems, stickyMatchingItems),
    [baseMatchingItems, stickyMatchingItems],
  );
  const effectiveTotalCount = clientPagination ? matchingItems.length : totalCount;
  const normalizedPage = useMemo(
    () =>
      normalizeCapabilityCenterPagination({ pageIndex, pageSize, totalCount: effectiveTotalCount }),
    [effectiveTotalCount, pageIndex, pageSize],
  );
  const visibleItems = useMemo(
    () =>
      clientPagination
        ? matchingItems.slice(
            normalizedPage.offset,
            normalizedPage.offset + normalizedPage.pageSize,
          )
        : matchingItems,
    [clientPagination, matchingItems, normalizedPage.offset, normalizedPage.pageSize],
  );
  const selected = useMemo(
    () =>
      visibleItems.find((item) => String(item.capability_id || "") === selectedId) ||
      visibleItems[0] ||
      null,
    [selectedId, visibleItems],
  );
  const libraryDetailItem = useMemo(
    () =>
      matchingItems.find((item) => String(item.capability_id || "") === libraryDetailId) || null,
    [libraryDetailId, matchingItems],
  );
  useEffect(() => {
    if (libraryDetailOpen && !loading && !libraryDetailItem) setLibraryDetailOpen(false);
  }, [libraryDetailItem, libraryDetailOpen, loading]);
  const libraryDetailActive =
    section === "library" && libraryDetailOpen && Boolean(libraryDetailItem);
  const pageRange = useMemo(
    () =>
      capabilityCenterPageRange({
        pageIndex: normalizedPage.pageIndex,
        pageSize: normalizedPage.pageSize,
        itemCount: visibleItems.length,
        totalCount: effectiveTotalCount,
      }),
    [effectiveTotalCount, normalizedPage.pageIndex, normalizedPage.pageSize, visibleItems.length],
  );

  useEffect(() => {
    setPageIndex(0);
  }, [query, section, stateFilter, typeFilter]);

  useEffect(() => {
    setStickyItems([]);
  }, [pageIndex, pageSize, query, section, showSystem, stateFilter, typeFilter]);

  const rememberStickyItem = useCallback((row: CapabilityOverviewItem) => {
    const capId = String(row.capability_id || "").trim();
    if (!capId) return;
    setStickyItems((current) =>
      current.filter((item) => String(item.capability_id || "").trim() !== capId).concat(row),
    );
  }, []);

  const toggleSlashVisibility = useCallback(
    async (row: CapabilityOverviewItem) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId || !canManageSlashCommandVisibility(row)) return;
      const hidden = isCapabilityHiddenFromSlashCommands(capId, hiddenIds);
      setBusyKey(`slash:${capId}`);
      setErr("");
      try {
        const resp = await api.updateGroupCapabilityVisibility(groupId, capId, {
          hidden: !hidden,
          actorId: "user",
          reason: "capability center slash command visibility",
        });
        if (!resp.ok) {
          setErr(resp.error?.message || t("capabilityCenter.failedSlashVisibility"));
          return;
        }
        rememberStickyItem(row);
        // The same read as every other state reload, so a failed or unusable read is reported.
        await loadState();
        publishCapabilityChanged(groupId);
      } finally {
        setBusyKey("");
      }
    },
    [groupId, hiddenIds, loadState, rememberStickyItem, setErr, t],
  );

  const executeRemoveCapability = useCallback(
    async (
      row: CapabilityOverviewItem,
      action: ReturnType<typeof capabilityCenterRemovalAction>,
    ) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId || action === "none") return;
      setBusyKey(`remove:${capId}`);
      setErr("");
      try {
        const resp = await api.uninstallCapability(groupId, capId, {
          actorId: "user",
          reason: `capability center ${action}`,
        });
        if (!resp.ok) {
          setErr(resp.error?.message || t("capabilityCenter.remove.failed"));
          return;
        }
        setRemovedCapabilityIds((current) => new Set([...current, capId]));
        await refresh();
        publishCapabilityChanged(groupId);
      } finally {
        setBusyKey("");
      }
    },
    [groupId, refresh, setErr, t],
  );

  const removeCapability = useCallback(
    (row: CapabilityOverviewItem, action: ReturnType<typeof capabilityCenterRemovalAction>) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId || action === "none") return;
      setConfirmDialog({
        title: t(`capabilityCenter.remove.confirmTitle.${action}`, {
          name: capabilityCenterDisplayName(row),
          id: capId,
        }),
        description: t(`capabilityCenter.remove.confirmDescription.${action}`, {
          name: capabilityCenterDisplayName(row),
          id: capId,
        }),
        confirmLabel: t(`capabilityCenter.remove.label.${action}`),
        tone: "destructive",
        onConfirm: () => executeRemoveCapability(row, action),
      });
    },
    [executeRemoveCapability, groupId, t],
  );

  const executeBlockCapability = useCallback(
    async (row: CapabilityOverviewItem, nextBlocked: boolean) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId) return;
      setBusyKey(`block:${capId}`);
      setErr("");
      try {
        // Blocking applies everywhere; lifting a block an agent set for this Group lifts it here.
        const scope = !nextBlocked && row.blocked_group && !row.blocked_global ? "group" : "global";
        const resp = await api.setCapabilityBlocked(
          capId,
          nextBlocked,
          "capability center policy update",
          groupId,
          scope,
        );
        if (!resp.ok) {
          setErr(resp.error?.message || t("capabilityCenter.block.failed"));
          return;
        }
        rememberStickyItem({
          ...row,
          blocked_global: nextBlocked,
          policy_level: nextBlocked ? "blocked" : "actionable",
          qualification_status: nextBlocked
            ? "blocked"
            : String(row.qualification_status || "").toLowerCase() === "blocked"
              ? "ready"
              : row.qualification_status,
        });
        await refresh();
        publishCapabilityChanged(groupId);
      } finally {
        setBusyKey("");
      }
    },
    [groupId, refresh, rememberStickyItem, setErr, t],
  );

  const toggleBlockCapability = useCallback(
    (row: CapabilityOverviewItem) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId) return;
      const blocked = capabilityCenterIsBlocked(row);
      setConfirmDialog({
        title: t(
          blocked
            ? "capabilityCenter.block.confirmUnblockTitle"
            : "capabilityCenter.block.confirmBlockTitle",
          { name: capabilityCenterDisplayName(row), id: capId },
        ),
        description: t(
          blocked
            ? "capabilityCenter.block.confirmUnblockDescription"
            : "capabilityCenter.block.confirmBlockDescription",
          { name: capabilityCenterDisplayName(row), id: capId },
        ),
        confirmLabel: t(
          blocked ? "capabilityCenter.block.unblock" : "capabilityCenter.block.block",
        ),
        tone: blocked ? "default" : "destructive",
        onConfirm: () => executeBlockCapability(row, !blocked),
      });
    },
    [executeBlockCapability, groupId, t],
  );

  const executeEnableCapability = useCallback(
    async (row: CapabilityOverviewItem) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId) return;
      setBusyKey(`enable:${capId}`);
      setErr("");
      try {
        const resp = await api.enableGroupCapability(groupId, capId, {
          enabled: true,
          scope: "group",
          actorId: "user",
          reason: "capability center enable",
        });
        if (!resp.ok) {
          if (resp.error?.code === "capability_conflict") await refresh();
          setErr(
            resp.error?.code === "capability_conflict"
              ? t("capabilityCenter.enable.conflict")
              : resp.error?.message || t("capabilityCenter.enable.failed"),
          );
          return;
        }
        rememberStickyItem(row);
        await refresh();
        publishCapabilityChanged(groupId);
      } finally {
        setBusyKey("");
      }
    },
    [groupId, refresh, rememberStickyItem, setErr, t],
  );

  // "Enabled" here also counts the user's own actor and session use, so Disable turns off
  // whichever of them the usage reports, then shows the state it reads back.
  const executeDisableCapability = useCallback(
    async (row: CapabilityOverviewItem) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId) return;
      setBusyKey(`enable:${capId}`);
      setErr("");
      let failure = "";
      let wrote = false;
      try {
        const { result, confirmed } = await capabilityCenterTurnOff({
          readUsage: async () => {
            const resp = await api.fetchGroupCapabilityState(groupId, "user", {
              capabilityId: capId,
              noCache: true,
            });
            if (resp.ok) return resp.result?.capability_usage || null;
            failure = resp.error?.message || "";
            return null;
          },
          turnOff: async (scope) => {
            wrote = true;
            const resp = await api.enableGroupCapability(groupId, capId, {
              enabled: false,
              scope,
              actorId: "user",
              reason: "capability center disable",
            });
            if (!resp.ok) failure = resp.error?.message || "";
            return resp.ok;
          },
        });
        const message = failure || t("capabilityCenter.enable.failed");
        if (result === "unread") {
          setErr(message);
          return;
        }
        if (wrote) rememberStickyItem(row);
        const nextState = await refresh();
        if (wrote) publishCapabilityChanged(groupId);
        // A read-back that failed reports its own error, and one a newer load replaced leaves
        // that load to show the state; neither is taken to mean the capability is off.
        if (result === "failed") {
          setErr(confirmed ? t("capabilityCenter.enable.partlyFailed", { message }) : message);
        } else if (nextState && capabilityCenterEnabledIds(nextState).has(capId)) {
          setErr(
            t("capabilityCenter.enable.stillEnabled", { name: capabilityCenterDisplayName(row) }),
          );
        }
      } finally {
        setBusyKey("");
      }
    },
    [groupId, refresh, rememberStickyItem, setErr, t],
  );

  const toggleEnableCapability = useCallback(
    (row: CapabilityOverviewItem) => {
      const capId = String(row.capability_id || "").trim();
      if (!groupId || !capId) return;
      const enabledIds = capabilityCenterEnabledIds(state);
      const enabled = enabledIds.has(capId);
      if (!enabled) {
        void executeEnableCapability(row);
        return;
      }
      setConfirmDialog({
        title: t("capabilityCenter.enable.confirmDisableTitle", {
          name: capabilityCenterDisplayName(row),
          id: capId,
        }),
        description: t("capabilityCenter.enable.confirmDisableDescription", {
          name: capabilityCenterDisplayName(row),
          id: capId,
        }),
        confirmLabel: t("capabilityCenter.enable.disable"),
        onConfirm: () => executeDisableCapability(row),
      });
    },
    [executeDisableCapability, executeEnableCapability, groupId, state, t],
  );

  const executeUpdateCapability = useCallback(
    async (row: CapabilityOverviewItem) => {
      const capId = String(row.capability_id || "").trim();
      const fingerprint = String(row.update?.recipe_fingerprint || "").trim();
      if (!capId || !fingerprint) return;
      setBusyKey(`update:${capId}`);
      setErr("");
      setUpdateOutcome(null);
      try {
        const resp = await api.updateCapabilityInstallation(capId, fingerprint, groupId);
        if (!resp.ok) {
          const code = String(resp.error?.code || "");
          setErr(
            UPDATE_ERROR_CODES.has(code)
              ? t(`capabilityCenter.update.error.${code}`)
              : resp.error?.message || t("capabilityCenter.update.failed"),
          );
          return;
        }
        setUpdateOutcome({ capabilityId: capId, state: String(resp.result?.state || "") });
        await refresh();
        if (groupId) publishCapabilityChanged(groupId);
      } finally {
        setBusyKey("");
      }
    },
    [groupId, refresh, setErr, t],
  );

  const confirmUpdateCapability = useCallback(
    (row: CapabilityOverviewItem) => {
      const capId = String(row.capability_id || "").trim();
      if (!capId || !row.update?.available) return;
      setConfirmDialog({
        title: t("capabilityCenter.update.confirmTitle", {
          name: capabilityCenterDisplayName(row),
        }),
        // A token MCP is switched without a check; each member checks it on next use.
        description: t(
          row.support?.auth === "bearer"
            ? "capabilityCenter.update.confirmDescriptionBearer"
            : "capabilityCenter.update.confirmDescription",
          { groups: Number(row.update.enabled_group_count || 0) },
        ),
        confirmLabel: t(
          row.update.reason === "recipe_changed"
            ? "capabilityCenter.update.update"
            : "capabilityCenter.update.verify",
        ),
        onConfirm: () => executeUpdateCapability(row),
      });
    },
    [executeUpdateCapability, t],
  );

  const deleteSource = useCallback(
    async (source: CapabilitySourceState) => {
      const sourceId = String(source.source_id || "").trim();
      if (!groupId || !sourceId || capabilityCenterSourceRemovalAction(source) === "none") return;
      setBusyKey(`source-delete:${sourceId}`);
      setErr("");
      try {
        const resp = await api.deleteCapabilitySource(groupId, sourceId, {
          actorId: "user",
          reason: "capability center source delete",
        });
        if (!resp.ok) {
          setErr(resp.error?.message || t("capabilityCenter.sources.deleteFailed"));
          return;
        }
        await refresh();
        publishCapabilityChanged(groupId);
      } finally {
        setBusyKey("");
      }
    },
    [groupId, refresh, setErr, t],
  );

  const confirmDeleteSource = useCallback(
    (source: CapabilitySourceState) => {
      const sourceId = String(source.source_id || "").trim();
      if (!groupId || !sourceId || capabilityCenterSourceRemovalAction(source) === "none") return;
      setConfirmDialog({
        title: t("capabilityCenter.sources.deleteConfirmTitle", {
          id: sourceId,
          count: Number(source.record_count || 0),
        }),
        description: t("capabilityCenter.sources.deleteConfirmDescription", {
          id: sourceId,
          count: Number(source.record_count || 0),
        }),
        confirmLabel: t("capabilityCenter.sources.delete"),
        tone: "destructive",
        onConfirm: () => deleteSource(source),
      });
    },
    [deleteSource, groupId, t],
  );

  if (!isOpen) return null;

  return (
    <div
      ref={modalRef}
      className={capabilityCenterRootClass()}
      role="dialog"
      aria-modal
      aria-label={t("capabilityCenter.title")}
      data-capability-center
    >
      <div className={capabilityCenterFrameClass()}>
        <aside className="hidden w-[248px] shrink-0 border-r border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] md:flex md:flex-col">
          <nav className="flex-1 space-y-1 overflow-y-auto px-2 py-3" data-capability-nav>
            {localizedSections.map((item) => {
              const Icon = item.icon;
              const active = section === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  className={`flex w-full items-center gap-3 rounded-lg px-3 py-2.5 text-left transition-colors ${
                    active
                      ? "bg-[var(--glass-bg-active)] text-[var(--color-text-primary)]"
                      : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-bg-hover)] hover:text-[var(--color-text-primary)]"
                  }`}
                  aria-current={active ? "page" : undefined}
                  onClick={() => setSection(item.id)}
                >
                  <LcdIcon icon={Icon} glyph={item.glyph} size={17} aria-hidden="true" />
                  <span className="min-w-0">
                    <span className={`block text-sm ${active ? "font-semibold" : "font-medium"}`}>
                      {item.label}
                    </span>
                    <span className="block truncate text-[11px] text-[var(--color-text-muted)]">
                      {item.hint}
                    </span>
                  </span>
                </button>
              );
            })}
          </nav>
          <div className="border-t border-[var(--glass-border-subtle)] px-4 py-3 text-xs text-[var(--color-text-muted)]">
            {section === "recommended"
              ? t("capabilityCenter.recommended.summary", {
                  total: recommendationCount(recommendedRows),
                  domains: recommendedRows.length,
                })
              : t("capabilityCenter.sidebarSummary", {
                  capabilities: totalCount || stats.total,
                  sources: Object.keys(sources || {}).length,
                })}
          </div>
        </aside>

        <main className="flex min-h-0 min-w-0 flex-1 flex-col">
          <header className="flex min-h-[56px] items-center justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-3 py-2 sm:px-4 sm:py-3 lg:px-6">
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <LcdIcon icon={BookOpen} glyph="book-open" size={18} aria-hidden="true" />
                <h2 className="min-w-0 truncate text-base font-semibold sm:text-lg">
                  {t("capabilityCenter.title")}
                </h2>
              </div>
              <p className="mt-0.5 hidden truncate text-xs text-[var(--color-text-muted)] sm:block">
                {groupId
                  ? t("capabilityCenter.scopeGroup", { name: groupTitle || groupId })
                  : t("capabilityCenter.headerHint")}
              </p>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              <TooltipIconButton label={t("capabilityCenter.refresh")}>
                {(referenceProps, setReference) => (
                  <span ref={setReference} {...referenceProps}>
                    <Button
                      type="button"
                      variant="outline"
                      size="iconSm"
                      className="text-[var(--color-text-primary)]"
                      aria-label={t("capabilityCenter.refresh")}
                      disabled={loading}
                      onClick={() => {
                        setStickyItems([]);
                        setRemovedCapabilityIds(new Set());
                        void refresh();
                      }}
                    >
                      <LcdIcon icon={RefreshCcw} glyph="reload" size={15} aria-hidden="true" />
                    </Button>
                  </span>
                )}
              </TooltipIconButton>
              {onClose ? (
                <TooltipIconButton label={t("capabilityCenter.close")}>
                  {(referenceProps, setReference) => (
                    <span ref={setReference} {...referenceProps}>
                      <Button
                        type="button"
                        variant="outline"
                        size="iconSm"
                        aria-label={t("capabilityCenter.close")}
                        onClick={onClose}
                        data-modal-close
                      >
                        <LcdIcon icon={X} glyph="close" size={17} aria-hidden="true" />
                      </Button>
                    </span>
                  )}
                </TooltipIconButton>
              ) : null}
            </div>
          </header>

          <div className="md:hidden" data-capability-nav>
            <UnderlineTabs
              ariaLabel={t("capabilityCenter.sectionNavigation")}
              tabs={localizedSections.map((item) => ({
                id: item.id,
                label: item.label,
                panelId: "capability-center-panel",
              }))}
              activeId={section}
              onChange={(id) => setSection(id as CapabilityCenterSection)}
              idBase="capability-center-sections"
              fill
            />
          </div>

          <div className="grid min-h-0 flex-1 grid-cols-1 lg:grid-cols-[minmax(0,1fr)_360px]">
            <section
              id="capability-center-panel"
              role="tabpanel"
              aria-labelledby={`capability-center-sections-tab-${section}`}
              className={`grid min-h-0 min-w-0 overflow-hidden border-[var(--glass-border-subtle)] lg:border-r ${
                section === "recommended" && !err
                  ? "grid-rows-[minmax(0,1fr)]"
                  : "grid-rows-[auto_minmax(0,1fr)]"
              }`}
            >
              {section === "recommended" && !err ? null : (
                <div
                  className={`min-w-0 border-[var(--glass-border-subtle)] ${libraryDetailActive ? "hidden lg:block" : ""} ${
                    section === "sources" && !err
                      ? "sm:border-b sm:px-4 sm:py-3 lg:px-6"
                      : "border-b px-3 py-2 sm:px-4 sm:py-3 lg:px-6"
                  }`}
                >
                  {section !== "recommended" ? (
                    <div className="hidden grid-cols-2 gap-2 sm:grid sm:grid-cols-4">
                      <Stat label={t("capabilityCenter.stats.skills")} value={stats.skills} />
                      <Stat label={t("capabilityCenter.stats.mcp")} value={stats.mcp} />
                      <Stat label={t("capabilityCenter.stats.packs")} value={stats.packs} />
                      <Stat label={t("capabilityCenter.stats.enabled")} value={stats.enabled} />
                    </div>
                  ) : null}
                  {listSection ? (
                    <>
                      <div className="mt-2 flex items-center gap-2 sm:mt-3">
                        <div className="relative min-w-0 flex-1">
                          <LcdIcon
                            icon={Search}
                            glyph="search"
                            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-[var(--color-text-muted)]"
                            size={15}
                            aria-hidden="true"
                          />
                          <input
                            className="h-9 w-full rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] pl-9 pr-3 text-sm outline-none sm:h-10 sm:pointer-fine:h-9"
                            data-lcd-field
                            value={query}
                            placeholder={t("capabilityCenter.searchPlaceholder")}
                            onChange={(event) => setQuery(event.target.value)}
                          />
                        </div>
                        <button
                          type="button"
                          className="inline-flex h-9 shrink-0 items-center gap-2 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 text-xs font-medium text-[var(--color-text-secondary)] sm:hidden"
                          aria-expanded={mobileControlsOpen}
                          onClick={() => setMobileControlsOpen((value) => !value)}
                          data-lcd-key
                        >
                          <LcdIcon
                            icon={SlidersHorizontal}
                            glyph="sliders-horizontal"
                            size={14}
                            aria-hidden="true"
                          />
                          <span>{t("capabilityCenter.filters")}</span>
                        </button>
                      </div>
                      <div className="mt-1 truncate text-xs text-[var(--color-text-muted)] sm:hidden">
                        {`${t(`capabilityCenter.typeOptions.${scopedTypeFilter}`)} · ${t(`capabilityCenter.stateOptions.${scopedStateFilter}`)} · ${pageRange.total || totalCount || stats.total}`}
                      </div>
                      <div
                        className={`${mobileControlsOpen ? "mt-2 flex" : "hidden"} flex-col gap-2 sm:mt-3 sm:flex sm:flex-row sm:flex-wrap sm:items-center`}
                        data-capability-filters
                      >
                        <div className="min-w-0 overflow-x-auto">
                          <SegmentedChoice
                            fill={false}
                            ariaLabel={t("capabilityCenter.typeFilter")}
                            value={scopedTypeFilter}
                            options={localizedTypeFilters.map((item) => ({
                              value: item.id,
                              label: item.label,
                            }))}
                            onChange={(value) => setTypeFilter(value as CapabilityCenterTypeFilter)}
                          />
                        </div>
                        <div className="flex min-w-0 items-center gap-2">
                          <div className="min-w-0 overflow-x-auto">
                            <SegmentedChoice
                              fill={false}
                              ariaLabel={t("capabilityCenter.stateFilter")}
                              value={scopedStateFilter}
                              options={localizedStateFilters.map((item) => ({
                                value: item.id,
                                label: item.label,
                              }))}
                              onChange={(value) =>
                                setStateFilter(value as CapabilityCenterStateFilter)
                              }
                            />
                          </div>
                          <button
                            type="button"
                            className={`min-h-[36px] shrink-0 self-start rounded-lg border px-3 text-xs font-medium pointer-fine:min-h-8 pointer-fine:text-[13px] sm:h-9 sm:pointer-fine:h-8 ${
                              showSystem
                                ? "border-[var(--glass-border-subtle)] bg-[var(--glass-bg-active)] text-[var(--color-text-primary)]"
                                : "border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-bg-hover)]"
                            }`}
                            aria-pressed={showSystem}
                            onClick={() => setShowSystem((value) => !value)}
                          >
                            {t("capabilityCenter.showSystem")}
                          </button>
                        </div>
                      </div>
                    </>
                  ) : null}
                  {err ? (
                    <SettingsNotice tone="error" role={null} className="mt-2 break-words">
                      {err}
                    </SettingsNotice>
                  ) : null}
                </div>
              )}

              {section === "sources" ? (
                <SourcesView sources={sources} busyKey={busyKey} onDelete={confirmDeleteSource} />
              ) : section === "recommended" ? (
                <div className="grid min-h-0">
                  <div
                    className={recommendedDetailOpen ? "hidden min-h-0 lg:grid" : "grid min-h-0"}
                  >
                    <CapabilityRecommendedView
                      rows={recommendedRows}
                      attentionItems={attentionItems}
                      groupTitle={groupId ? groupTitle || groupId : ""}
                      loading={loading}
                      selectedId={String(recommendedSelected?.capability_id || "")}
                      explicit={
                        Boolean(recommendedId) &&
                        recommendedSelected?.capability_id === recommendedId
                      }
                      onSelect={(capabilityId) => {
                        setRecommendedId(capabilityId);
                        setRecommendedDetailOpen(true);
                      }}
                    />
                  </div>
                  {recommendedDetailOpen && recommendedSelected ? (
                    <div className="min-h-0 overflow-y-auto lg:hidden" data-capability-detail-page>
                      <div className="px-3 pt-3 sm:px-4">
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          autoFocus
                          onClick={() => setRecommendedDetailOpen(false)}
                        >
                          <LcdIcon
                            icon={ChevronLeft}
                            glyph="chevron-left"
                            size={14}
                            aria-hidden="true"
                          />
                          <span>{t("capabilityCenter.recommended.backToList")}</span>
                        </Button>
                      </div>
                      <CapabilityDetails
                        layout="page"
                        item={recommendedSelected}
                        state={state}
                        hiddenIds={hiddenIds}
                        groupId={groupId}
                        domains={domains}
                        busyKey={busyKey}
                        onToggleSlash={toggleSlashVisibility}
                        onToggleBlock={toggleBlockCapability}
                        onToggleEnable={toggleEnableCapability}
                        onRemove={removeCapability}
                        onUpdate={confirmUpdateCapability}
                        updateOutcome={updateOutcome}
                      />
                    </div>
                  ) : null}
                </div>
              ) : (
                <div className="grid min-h-0">
                  <div
                    className={
                      libraryDetailActive
                        ? "hidden min-h-0 grid-rows-[minmax(0,1fr)_auto] lg:grid"
                        : "grid min-h-0 grid-rows-[minmax(0,1fr)_auto]"
                    }
                  >
                    <CapabilityTable
                      items={visibleItems}
                      selectedId={String(selected?.capability_id || "")}
                      state={state}
                      hiddenIds={hiddenIds}
                      busyKey={busyKey}
                      loading={loading}
                      onSelect={(capabilityId) => {
                        setSelectedId(capabilityId);
                        setLibraryDetailId(capabilityId);
                        setLibraryDetailOpen(true);
                      }}
                      onToggleSlash={toggleSlashVisibility}
                      onRemove={removeCapability}
                      onToggleBlock={toggleBlockCapability}
                      onToggleEnable={toggleEnableCapability}
                    />
                    <CapabilityPaginationBar
                      loading={loading}
                      pageIndex={normalizedPage.pageIndex}
                      pageSize={normalizedPage.pageSize}
                      totalPages={normalizedPage.totalPages}
                      totalCount={pageRange.total}
                      rangeFrom={pageRange.from}
                      rangeTo={pageRange.to}
                      hasMore={clientPagination ? false : hasMore}
                      onPageIndexChange={setPageIndex}
                      onPageSizeChange={(nextPageSize) => {
                        setPageSize(nextPageSize);
                        setPageIndex(0);
                      }}
                    />
                  </div>
                  {libraryDetailActive && libraryDetailItem ? (
                    <div className="min-h-0 overflow-y-auto lg:hidden" data-capability-detail-page>
                      <div className="px-3 pt-3 sm:px-4">
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          autoFocus
                          onClick={() => {
                            setLibraryDetailOpen(false);
                            restoreLibraryRowFocus(libraryDetailId);
                          }}
                        >
                          <LcdIcon
                            icon={ChevronLeft}
                            glyph="chevron-left"
                            size={14}
                            aria-hidden="true"
                          />
                          <span>{t("capabilityCenter.library.backToList")}</span>
                        </Button>
                      </div>
                      <CapabilityDetails
                        layout="page"
                        item={libraryDetailItem}
                        state={state}
                        hiddenIds={hiddenIds}
                        groupId={groupId}
                        domains={domains}
                        busyKey={busyKey}
                        onToggleSlash={toggleSlashVisibility}
                        onToggleBlock={toggleBlockCapability}
                        onToggleEnable={toggleEnableCapability}
                        onRemove={removeCapability}
                        onUpdate={confirmUpdateCapability}
                        updateOutcome={updateOutcome}
                      />
                    </div>
                  ) : null}
                </div>
              )}
            </section>

            {section === "sources" ? (
              <SourcesSummary sources={sources} />
            ) : (
              <CapabilityDetails
                item={section === "recommended" ? recommendedSelected : selected}
                state={state}
                hiddenIds={hiddenIds}
                groupId={groupId}
                domains={domains}
                busyKey={busyKey}
                onToggleSlash={toggleSlashVisibility}
                onToggleBlock={toggleBlockCapability}
                onToggleEnable={toggleEnableCapability}
                onRemove={removeCapability}
                onUpdate={confirmUpdateCapability}
                updateOutcome={updateOutcome}
              />
            )}
          </div>
        </main>
        <Dialog
          open={Boolean(confirmDialog)}
          onOpenChange={(open) => {
            if (!open && !busyKey) setConfirmDialog(null);
          }}
        >
          <DialogContent className="w-[min(calc(100vw-1.5rem),28rem)] p-5">
            <DialogHeader>
              <DialogTitle>{confirmDialog?.title || ""}</DialogTitle>
              <DialogDescription className="leading-6">
                {confirmDialog?.description || ""}
              </DialogDescription>
            </DialogHeader>
            <DialogFooter className="mt-5">
              <Button
                type="button"
                variant="outline"
                onClick={() => setConfirmDialog(null)}
                disabled={Boolean(busyKey)}
              >
                {t("capabilityCenter.confirm.cancel")}
              </Button>
              <Button
                type="button"
                variant={confirmDialog?.tone === "destructive" ? "destructive" : "default"}
                disabled={Boolean(busyKey)}
                onClick={() => {
                  const pending = confirmDialog;
                  if (!pending) return;
                  void Promise.resolve(pending.onConfirm()).then(() => setConfirmDialog(null));
                }}
              >
                {confirmDialog?.confirmLabel || t("capabilityCenter.confirm.confirm")}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      </div>
    </div>
  );
}
