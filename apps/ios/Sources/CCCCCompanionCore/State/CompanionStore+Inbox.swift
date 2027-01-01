import Foundation

@MainActor
extension CompanionStore {
    public func refreshAll() async {
        guard !isRefreshing else { return }
        isRefreshing = true
        defer { isRefreshing = false }

        // 纯 HTTP 模式先冲刷 Swift 本地离线队列；Rust 模式由核心在 refresh 时自行冲刷
        if !adapter.managesOfflineQueue {
            await flushOfflineQueue(silent: true)
        }

        for host in hosts where !host.isRevoked {
            if hostStates[host.hostId] == nil {
                hostStates[host.hostId] = .syncing
            }
        }

        let outcomes = await adapter.refreshAllHosts(hosts)
        await applyRefreshOutcomes(outcomes)
        await reloadPendingOfflineActions()
        scheduleChatRefresh()
    }

    func applyRefreshOutcomes(_ outcomes: [HostRefreshOutcome]) async {
        var revokedIDs: [String] = []
        var newlyAppeared: [InboxRowModel] = []

        var updatedHosts = hosts
        for outcome in outcomes {
            guard updatedHosts.contains(where: { $0.hostId == outcome.hostId && !$0.isRevoked }) else { continue }
            if outcome.summary != nil || outcome.connectionState == .revoked {
                cachedGroups.removeValue(forKey: outcome.hostId)
            }
            if hostStates[outcome.hostId] != outcome.connectionState {
                hostStates[outcome.hostId] = outcome.connectionState
            }
            if let idx = updatedHosts.firstIndex(where: { $0.hostId == outcome.hostId }) {
                if let mode = outcome.transportMode {
                    updatedHosts[idx].transportMode = mode
                    // Rust 核心返回完整 HostView 时同步覆写 relay/指纹，避免清空远端中转后残留旧值
                    let normalizedRelay = outcome.relayUrl?.trimmingCharacters(in: .whitespacesAndNewlines)
                    updatedHosts[idx].relayUrl = (normalizedRelay?.isEmpty == false) ? normalizedRelay : nil
                    let normalizedFP = outcome.e2eeFingerprint?.trimmingCharacters(in: .whitespacesAndNewlines)
                    updatedHosts[idx].e2eeFingerprint = (normalizedFP?.isEmpty == false) ? normalizedFP : nil
                } else {
                    if !outcome.connectionState.isHealthy {
                        updatedHosts[idx].transportMode = .offline
                    }
                    if let relay = outcome.relayUrl {
                        updatedHosts[idx].relayUrl = relay.isEmpty ? nil : relay
                    }
                    if let fp = outcome.e2eeFingerprint {
                        updatedHosts[idx].e2eeFingerprint = fp.isEmpty ? nil : fp
                    }
                }
            }
            if outcome.connectionState == .revoked {
                if let idx = updatedHosts.firstIndex(where: { $0.hostId == outcome.hostId }) {
                    updatedHosts[idx].isRevoked = true
                    revokedIDs.append(outcome.hostId)
                }
                summaries.removeValue(forKey: outcome.hostId)
                clearChatCache(for: outcome.hostId)
            } else if let summary = outcome.summary {
                if summaries[outcome.hostId] != summary { summaries[outcome.hostId] = summary }
                if let idx = updatedHosts.firstIndex(where: { $0.hostId == outcome.hostId }) {
                    updatedHosts[idx].lastSyncedAt = Date()
                }
                let serverResolved = Set(summary.items.filter(\.isResolved).map(\.id))
                optimisticallyResolvedIds.subtract(serverResolved)
            }
        }

        if updatedHosts != hosts {
            hosts = updatedHosts
            scheduleSaveHosts()
        }
        lastUpdatedAt = Date()

        let currentNeedsYou = allRows(for: .needsYou)
        let currentIds = Set(currentNeedsYou.map(\.id))
        staleRequesterItemIds.formIntersection(currentIds)
        let now = Date()
        notifiedQuotaWindows = notifiedQuotaWindows.filter { $0.value > now }
        for row in currentNeedsYou {
            if let reset = row.item.quotaReset {
                let key = "\(row.item.hostId)::\(row.item.groupId)::\(reset.timeIntervalSince1970)"
                if reset <= now || notifiedQuotaWindows.updateValue(reset, forKey: key) != nil { continue }
            }
            if hasCompletedInitialSync && !knownNeedsYouIds.contains(row.id) {
                newlyAppeared.append(row)
            }
        }
        knownNeedsYouIds = currentIds
        hasCompletedInitialSync = true

        publishWidgetSnapshot(activeRows: currentNeedsYou)
        if !newlyAppeared.isEmpty {
            onNeedsYouItemsAppeared?(newlyAppeared)
        }
        for id in revokedIDs { try? await adminAuthStore.clear(hostID: id) }
    }

    private func scheduleSaveHosts() {
        let snapshot = hosts
        let storeRef = hostStore
        Task {
            try? await storeRef.saveHosts(snapshot)
        }
    }

    /// 收到 APNs wake-only 推送后仅精准唤醒目标 Host（若无匹配则全量刷新），统一复用完整状态投影。
    public func handleWakeNotification(payload: PushWakePayload) async {
        await ensureBootstrapped()
        guard let host = hosts.first(where: { $0.hostId == payload.hostId }) else {
            await refreshAll()
            return
        }
        let outcomes = await adapter.refreshAllHosts([host])
        await applyRefreshOutcomes(outcomes)
        await reloadPendingOfflineActions()
    }

    // MARK: - Derived Projections (Needs you / Working / Settled)

    /// Remove this alert on this device only. No runtime, permission or reply mutation.
    @discardableResult
    public func dismissMemberError(item: NeedsYouItem) -> Bool {
        guard item.kind == .memberError, !item.isResolved, !isDismissedError(item),
              summaries[item.hostId]?.items.contains(where: { $0.id == item.id && !$0.isResolved }) == true
        else { return false }
        dismissedErrors[item.hostId, default: [:]][item.errorKey] = item.errorAnchor
        preferencesStore.saveDismissedErrors(dismissedErrors)
        publishWidgetSnapshot()
        return true
    }

    private func isDismissedError(_ item: NeedsYouItem) -> Bool {
        item.isDismissed(in: dismissedErrors)
    }

    public var allGroups: [GroupSummary] {
        let hostNames = Dictionary(uniqueKeysWithValues: hosts.map { ($0.hostId, $0.displayName) })
        var result: [GroupSummary] = []
        for host in hosts where !host.isRevoked {
            let summary = summaries[host.hostId]
            guard let groups = summary?.groups ?? cachedGroups[host.hostId] else { continue }
            let hostName = hostNames[host.hostId] ?? host.displayName
            let hidden = (summary?.items ?? []).reduce(into: [String: Int]()) { counts, item in
                if isDismissedError(item) { counts[item.groupId, default: 0] += 1 }
            }
            for group in groups {
                result.append(
                    GroupSummary(
                        hostId: host.hostId,
                        hostName: hostName,
                        groupId: group.groupId,
                        title: group.title,
                        unreadCount: group.unreadCount,
                        runningCount: group.runningCount,
                        needsYouCount: max(0, group.needsYouCount - hidden[group.groupId, default: 0])
                    )
                )
            }
        }
        return result.sorted { lhs, rhs in
            if lhs.needsYouCount != rhs.needsYouCount {
                return lhs.needsYouCount > rhs.needsYouCount
            }
            if lhs.runningCount != rhs.runningCount {
                return lhs.runningCount > rhs.runningCount
            }
            return lhs.title.localizedCaseInsensitiveCompare(rhs.title) == .orderedAscending
        }
    }

    /// 按主机缓存归档列表。仅隐藏分组入口，保留待办、通知和详情跳转。
    public func updateArchivedGroups(_ groupIds: [String], forHostId hostId: String) {
        guard hosts.contains(where: { $0.hostId == hostId && $0.supportsNativeWorkspace }) else { return }
        let ids = Set(groupIds.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty })
        guard ids != archivedGroupIdsByHost[hostId, default: []] else { return }
        archivedGroupIdsByHost[hostId] = ids.isEmpty ? nil : ids
        preferencesStore.saveArchivedGroups(archivedGroupIdsByHost)
    }

    public var filteredGroups: [GroupSummary] {
        allGroups.filter { group in
            if let selectedHostId, group.hostId != selectedHostId { return false }
            return archivedGroupIdsByHost[group.hostId]?.contains(group.groupId) != true
        }
    }

    public var workingGroups: [GroupSummary] {
        chatGroups.filter { $0.runningCount > 0 }
    }

    /// 供「暂无待处理」空态或轻量群聊入口展示当前筛选下的全部可用工作组。
    public var chatGroups: [GroupSummary] {
        let query = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        return filteredGroups.filter { group in
            if !query.isEmpty {
                return group.title.localizedCaseInsensitiveContains(query)
                    || group.hostName.localizedCaseInsensitiveContains(query)
            }
            return true
        }
    }

    /// 当前筛选下暂无活跃运行任务的空闲工作组（使首页有待办时也能随时点进空闲群发指令）。
    public var idleChatGroups: [GroupSummary] {
        chatGroups.filter { $0.runningCount == 0 }
    }

    /// 查找或构造指定工作组摘要（供待办详情页一键直达群聊抽屉）。
    public func groupSummary(
        hostId: String,
        groupId: String,
        fallbackHostName: String,
        fallbackTitle: String
    ) -> GroupSummary {
        if let existing = allGroups.first(where: { $0.hostId == hostId && $0.groupId == groupId }) {
            return existing
        }
        return GroupSummary(
            hostId: hostId,
            hostName: fallbackHostName,
            groupId: groupId,
            title: fallbackTitle,
            unreadCount: 0,
            runningCount: 0,
            needsYouCount: 0
        )
    }

    public var needsYouRows: [InboxRowModel] {
        filteredRows(for: .needsYou)
    }

    public var settledRows: [InboxRowModel] {
        filteredRows(for: .settled)
    }

    /// 全局（不受筛选影响）待处理数量，用于 App 角标、小组件与 Live Activity。
    public var totalNeedsYouCount: Int {
        allRows(for: .needsYou).count
    }

    /// 条目是否仍在等用户处理（不受筛选与搜索影响）。
    public func isAwaitingUser(itemId: String) -> Bool {
        allRows(for: .needsYou).contains { $0.id == itemId }
    }

    /// 统计指定主机当前待处理数量，用于多主机工作台切换入口角标展示。
    public func needsYouCount(forHostId hostId: String) -> Int {
        allRows(for: .needsYou).filter { $0.item.hostId == hostId }.count
    }

    public var unhealthyHosts: [HostRecord] {
        hosts.filter { host in
            guard let state = hostStates[host.hostId] else { return host.isRevoked }
            return !state.isHealthy
        }
    }

    func allRows(for bucket: InboxSectionBucket) -> [InboxRowModel] {
        let hostNames = Dictionary(uniqueKeysWithValues: hosts.map { ($0.hostId, $0.displayName) })
        var rows: [InboxRowModel] = []

        for host in hosts {
            guard let summary = summaries[host.hostId] else { continue }
            let groupTitleMap = Dictionary(uniqueKeysWithValues: summary.groups.map { ($0.groupId, $0.title) })
            let hostName = hostNames[host.hostId] ?? host.displayName

            for item in summary.items where !isDismissedError(item) {
                let effectiveBucket: InboxSectionBucket
                if item.isResolved || optimisticallyResolvedIds.contains(item.id) {
                    effectiveBucket = .settled
                } else {
                    effectiveBucket = item.kind.defaultBucket
                }
                guard effectiveBucket == bucket else { continue }

                let groupTitle = groupTitleMap[item.groupId] ?? item.groupTitleHint ?? item.groupId
                let hasPending = pendingOfflineActions.contains { action in
                    Self.offlineActionMatches(
                        action,
                        item: item,
                        mappedTargetId: submittedActionTargets[action.idempotencyKey]
                    )
                }
                rows.append(
                    InboxRowModel(
                        item: item,
                        hostName: hostName,
                        groupTitle: groupTitle,
                        hasPendingOfflineAction: hasPending,
                        hasDraft: !(draftsByItemId[item.id]?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true)
                    )
                )
            }
        }

        return rows.sorted { lhs, rhs in
            if lhs.item.kind.priorityRank != rhs.item.kind.priorityRank {
                return lhs.item.kind.priorityRank < rhs.item.kind.priorityRank
            }
            let lhsDate = lhs.item.sinceDate ?? .distantPast
            let rhsDate = rhs.item.sinceDate ?? .distantPast
            return lhsDate > rhsDate
        }
    }

    /// 仅未指定条目的群链接可打开群内待办。精确链接失效时不能改指另一条审批。
    public func resolveRow(hostId: String, groupId: String, itemId: String?) -> InboxRowModel? {
        let candidates = allRows(for: .needsYou) + allRows(for: .settled)
        if let itemId {
            guard !itemId.isEmpty else { return nil }
            return candidates.first {
                $0.id == itemId &&
                    (hostId.isEmpty || $0.item.hostId == hostId) &&
                    (groupId.isEmpty || $0.item.groupId == groupId)
            }
        }
        guard !hostId.isEmpty, !groupId.isEmpty else { return nil }
        return candidates.first(where: { $0.item.hostId == hostId && $0.item.groupId == groupId })
    }

    /// 判断一条离线排队动作是否对应某个 `NeedsYouItem`（兼容 Swift 本地队列与 Rust SQLite 队列的 ID 形态）。
    public static func offlineActionMatches(
        _ action: OfflineAction,
        item: NeedsYouItem,
        mappedTargetId: String? = nil
    ) -> Bool {
        if action.targetItemId == item.id || mappedTargetId == item.id {
            return true
        }
        guard action.hostId == item.hostId && action.groupId == item.groupId else {
            return false
        }
        switch action.payload {
        case .approve(_, let approvalId, _, _, let sourceEventId, _),
             .deny(_, let approvalId, _, _, let sourceEventId, _):
            if let approvalId, !approvalId.isEmpty, approvalId == item.approvalId {
                return true
            }
            if let sourceEventId, !sourceEventId.isEmpty, sourceEventId == item.sourceEventId {
                return true
            }
            return false
        case .selectOption(let sourceEventId, _, _),
             .reply(let sourceEventId, _, _):
            if let sourceEventId, !sourceEventId.isEmpty, sourceEventId == item.sourceEventId {
                return true
            }
            return false
        case .markRead(_, let eventId):
            if let eventId, !eventId.isEmpty,
               eventId == item.sourceEventId || eventId == item.resolutionEventId
            {
                return true
            }
            return false
        }
    }

    private func filteredRows(for bucket: InboxSectionBucket) -> [InboxRowModel] {
        let query = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        return allRows(for: bucket).filter { row in
            if let selectedHostId, row.item.hostId != selectedHostId {
                return false
            }
            if !query.isEmpty {
                return row.item.summary.localizedCaseInsensitiveContains(query)
                    || row.item.actorId.localizedCaseInsensitiveContains(query)
                    || row.groupTitle.localizedCaseInsensitiveContains(query)
                    || row.hostName.localizedCaseInsensitiveContains(query)
            }
            return true
        }
    }
}
