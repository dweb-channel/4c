import Foundation

@MainActor
extension CompanionStore {
    // MARK: - On-Demand Group Context (Lazy Load)

    func chatHost(hostId: String, groupId: String) -> HostRecord? {
        hosts.first { host in
            host.hostId == hostId && !host.isRevoked && host.hasScope(.read) &&
                (host.allowedGroups.isEmpty || host.allowedGroups.contains(groupId))
        }
    }

    public func canChat(in group: GroupSummary) -> Bool {
        chatHost(hostId: group.hostId, groupId: group.groupId)?.hasScope(.reply) == true
    }

    public func openGroupChat(_ group: GroupSummary) async {
        guard !Task.isCancelled, chatHost(hostId: group.hostId, groupId: group.groupId) != nil else { return }
        if let previous = openChat, previous.id != group.id { closeGroupChat(previous) }
        openChat = group
        if let last = recentChats[group.id], last.duration(to: .now) < .seconds(5),
           threadMessagesByKey[group.id] != nil { return }
        await loadGroupContextIfNeeded(hostId: group.hostId, groupId: group.groupId, limit: 24, force: true)
    }

    public func closeGroupChat(_ group: GroupSummary) {
        guard openChat?.id == group.id else { return }
        openChat = nil
        chatRefresh?.cancel()
        chatRefresh = nil
    }

    func scheduleChatRefresh() {
        guard let group = openChat, chatRefresh == nil else { return }
        chatRefresh = Task { [weak self] in
            do { try await Task.sleep(for: .milliseconds(180)) } catch { return }
            await self?.threadReads[group.id]?.task.value
            guard !Task.isCancelled, let self, self.openChat?.id == group.id else { return }
            self.chatRefresh = nil
            await self.loadGroupContextIfNeeded(hostId: group.hostId, groupId: group.groupId,
                                                limit: 24, force: true, silent: true)
        }
    }

    func clearChatCache(for hostId: String) {
        if let group = openChat, group.hostId == hostId { closeGroupChat(group) }
        cachedGroups.removeValue(forKey: hostId)
        let prefix = hostId + "::"
        for (key, read) in threadReads where key.hasPrefix(prefix) {
            read.task.cancel()
            threadReads.removeValue(forKey: key)
            loadingThreadKeys.remove(key)
        }
        threadMessagesByKey = threadMessagesByKey.filter { !$0.key.hasPrefix(prefix) }
        recentChats = recentChats.filter { !$0.key.hasPrefix(prefix) }
        chatOrder.removeAll { $0.hasPrefix(prefix) }
    }

    // Keep a small set of hot conversations. Freshness is independent of eviction:
    // an SSE invalidation should never leave an entry untracked.
    private func rememberChat(_ key: String) {
        chatOrder.removeAll { $0 == key }
        chatOrder.append(key)
        while chatOrder.count > 8, let index = chatOrder.firstIndex(where: {
            $0 != openChat?.id && !sendingChats.contains($0) && threadReads[$0] == nil
        }) {
            let evicted = chatOrder.remove(at: index)
            recentChats.removeValue(forKey: evicted)
            threadMessagesByKey.removeValue(forKey: evicted)
        }
    }

    public func loadGroupContextIfNeeded(
        hostId: String,
        groupId: String,
        limit: Int = 12,
        force: Bool = false,
        silent: Bool = false,
        preserving optimistic: ThreadMessage? = nil
    ) async {
        let key = "\(hostId)::\(groupId)"
        if !force && threadMessagesByKey[key] != nil { return }
        if let active = threadReads[key] {
            await active.task.value
            // A receipt needs a read that started after the send. A short
            // details read also cannot satisfy a full conversation request.
            if optimistic == nil && active.limit >= limit { return }
        }
        guard !Task.isCancelled, threadReads[key] == nil, !sendingChats.contains(key),
              let host = chatHost(hostId: hostId, groupId: groupId) else { return }
        let read = Task {
            defer {
                if !Task.isCancelled {
                    self.threadReads.removeValue(forKey: key)
                    if limit >= 24 && self.threadMessagesByKey[key] != nil { self.rememberChat(key) }
                }
            }
            await self.readGroupContext(host: host, groupId: groupId, limit: limit,
                                        silent: silent, preserving: optimistic)
        }
        threadReads[key] = (limit, read)
        await read.value
    }

    private func readGroupContext(host: HostRecord, groupId: String, limit: Int,
                                  silent: Bool, preserving optimistic: ThreadMessage?) async {
        let hostId = host.hostId
        let key = "\(hostId)::\(groupId)"
        func isCurrent() -> Bool {
            !Task.isCancelled && chatHost(hostId: hostId, groupId: groupId)?.deviceId == host.deviceId
        }

        if !silent {
            loadingThreadKeys.insert(key)
        }
        defer {
            if !silent && !Task.isCancelled {
                loadingThreadKeys.remove(key)
            }
        }

        if threadMessagesByKey[key] == nil, limit >= 24 {
            let cached = await adapter.cachedGroupMessages(host: host, groupId: groupId, limit: limit)
            guard isCurrent(), threadMessagesByKey[key] == nil else { return }
            if !cached.isEmpty { threadMessagesByKey[key] = cached }
        }
        let previous = threadMessagesByKey[key]
        do {
            var messages = try await adapter.fetchGroupContext(host: host, groupId: groupId, limit: limit)
            guard isCurrent(), !sendingChats.contains(key), threadMessagesByKey[key] == previous else { return }
            if let optimistic, !messages.contains(where: { $0.isUser && $0.text == optimistic.text }) {
                messages.append(optimistic)
            }
            if messages != previous { threadMessagesByKey[key] = messages }
            if limit >= 24 { recentChats[key] = .now }
        } catch {
            if !silent && isCurrent() {
                showBanner(error.localizedDescription, tone: .warning)
            }
        }
    }

    // MARK: - QR Pairing & Host Management

    public func completePairing(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        relayAuthToken: String? = nil
    ) async throws -> HostRecord {
        let record = try await adapter.pairWithQR(
            payload: payload,
            endpoint: endpoint,
            hostDisplayName: hostDisplayName,
            deviceName: deviceName,
            relayAuthToken: relayAuthToken,
            identityStore: identityStore
        )

        // 首次配对真实 Host 后永久退场示例数据，避免演示卡片混入真实收件箱或在删空后重现
        await hostStore.markDemoHostsRetired()
        let demoIds = hosts.filter(\.isDemo).map(\.hostId)
        for demoId in demoIds {
            summaries.removeValue(forKey: demoId)
            hostStates.removeValue(forKey: demoId)
            _ = try? await hostStore.remove(hostId: demoId)
        }
        if let selectedHostId, demoIds.contains(selectedHostId) {
            self.selectedHostId = nil
        }

        hosts = try await hostStore.upsert(record)
        clearChatCache(for: record.hostId)
        hostStates[record.hostId] = .online
        showBanner(L10n.f("banner.paired_with", record.displayName), tone: .success)
        onHostPaired?(record)
        await refreshAll()
        return record
    }

    /// 配置或清空指定 Host 的远端加密中转地址与可选口令。
    public func updateHostRelay(
        host: HostRecord,
        relayUrl: String?,
        relayAuthToken: String?
    ) async throws {
        let cleanedUrl = relayUrl?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveUrl = (cleanedUrl?.isEmpty == false) ? cleanedUrl : nil
        let cleanedToken = relayAuthToken?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveToken = (cleanedToken?.isEmpty == false) ? cleanedToken : nil

        try await adapter.setHostRelay(
            host: host,
            relayUrl: effectiveUrl,
            relayAuthToken: effectiveToken
        )

        if let idx = hosts.firstIndex(where: { $0.hostId == host.hostId }) {
            hosts[idx].relayUrl = effectiveUrl
            try? await hostStore.saveHosts(hosts)
        }
        showBanner(
            effectiveUrl == nil ? L10n.t("banner.relay_cleared") : L10n.t("banner.relay_saved"),
            tone: .success
        )
        await refreshAll()
    }

    /// 撤销单个 Host 并清理本机凭据与待发队列；其余 Host 完全不受影响。
    public func revokeAndRemoveHost(_ host: HostRecord) async {
        if !host.isDemo && !host.isRevoked {
            try? await adapter.revokeDevice(host: host, deviceId: host.deviceId)
        }
        identityStore.deleteDeviceToken(for: host.hostId)
        clearChatCache(for: host.hostId)
        try? await adminAuthStore.clear(hostID: host.hostId)
        pendingOfflineActions = await offlineQueue.removeAll(forHostId: host.hostId)
        summaries.removeValue(forKey: host.hostId)
        hostStates.removeValue(forKey: host.hostId)
        let hostPrefix = "\(host.hostId)::"
        pendingDrafts = pendingDrafts.filter { !$0.key.hasPrefix(hostPrefix) }
        let removedDrafts = draftsByItemId.keys.filter { $0.hasPrefix(hostPrefix) }
        if !removedDrafts.isEmpty {
            for key in removedDrafts { draftsByItemId.removeValue(forKey: key) }
            preferencesStore.saveDrafts(draftsByItemId)
        }
        let removedRecipients = lastRecipientByGroupKey.keys.filter { $0.hasPrefix(hostPrefix) }
        if !removedRecipients.isEmpty {
            for key in removedRecipients { lastRecipientByGroupKey.removeValue(forKey: key) }
            preferencesStore.saveLastRecipients(lastRecipientByGroupKey)
        }
        if hostAliasesById.removeValue(forKey: host.hostId) != nil {
            preferencesStore.saveHostAliases(hostAliasesById)
        }
        if dismissedErrors.removeValue(forKey: host.hostId) != nil {
            preferencesStore.saveDismissedErrors(dismissedErrors)
        }
        if archivedGroupIdsByHost.removeValue(forKey: host.hostId) != nil {
            preferencesStore.saveArchivedGroups(archivedGroupIdsByHost)
        }
        if selectedHostId == host.hostId {
            selectedHostId = nil
        }
        if let updated = try? await hostStore.remove(hostId: host.hostId) {
            hosts = updated
        } else {
            hosts.removeAll { $0.hostId == host.hostId }
        }
        if !host.isDemo || hosts.isEmpty {
            await hostStore.markDemoHostsRetired()
        }
        await reloadPendingOfflineActions()
        publishWidgetSnapshot()
        showBanner(L10n.f("banner.disconnected", host.displayName), tone: .neutral)
    }

    public func registerAPNsTokenAcrossHosts(_ hexToken: String, sandbox: Bool) async {
        for host in hosts where !host.isRevoked && !host.isDemo {
            await registerAPNsToken(hexToken, for: host, sandbox: sandbox)
        }
    }

    public func registerAPNsToken(_ hexToken: String, for host: HostRecord, sandbox: Bool) async {
        guard !host.isRevoked && !host.isDemo else { return }
        let request = PushDeviceRegisterRequest(
            platform: .apns,
            deviceToken: hexToken,
            deviceId: host.deviceId,
            sandbox: sandbox
        )
        _ = try? await adapter.registerPushToken(host: host, request: request)
    }

    public func loadDevicePublicKeyFingerprint() -> String {
        guard let identity = try? identityStore.loadOrCreateIdentity() else {
            return L10n.t("common.unavailable")
        }
        let key = identity.publicKeyBase64
        guard key.count > 16 else { return key }
        return "\(key.prefix(8))…\(key.suffix(8))"
    }

    public func showBanner(_ message: String, tone: FeedbackBanner.Tone = .neutral) {
        let current = FeedbackBanner(message: message, tone: tone)
        banner = current
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(3.6))
            guard let self, self.banner?.id == current.id else { return }
            self.banner = nil
        }
    }

    public func dismissBanner() {
        banner = nil
    }

    // MARK: - Snapshot Sync (WidgetKit & ActivityKit)

    func publishWidgetSnapshot(activeRows rows: [InboxRowModel]? = nil) {
        let activeRows = rows ?? allRows(for: .needsYou)
        let approvalCount = activeRows.filter { $0.item.kind == .waitingApproval }.count
        let replyCount = activeRows.filter { $0.item.kind == .waitingReply }.count
        let errorCount = activeRows.filter { $0.item.kind == .memberError }.count
        let workingCount = allGroups.filter { $0.runningCount > 0 }.count
        let onlineCount = hosts.filter { hostStates[$0.hostId]?.isHealthy == true }.count

        let topItems = activeRows.prefix(3).map { row in
            CompanionWidgetSnapshot.PreviewItem(
                id: row.id,
                hostId: row.item.hostId,
                groupId: row.item.groupId,
                hostName: row.hostName,
                groupTitle: row.groupTitle,
                actorId: row.item.actorId,
                kind: row.item.kind,
                summary: row.item.displaySummary
            )
        }

        let snapshot = CompanionWidgetSnapshot(
            updatedAt: Date(),
            totalNeedsYouCount: activeRows.count,
            waitingApprovalCount: approvalCount,
            waitingReplyCount: replyCount,
            memberErrorCount: errorCount,
            activeWorkingGroupsCount: workingCount,
            onlineHostsCount: onlineCount,
            totalHostsCount: hosts.count,
            topItems: topItems
        )
        SharedSnapshotBridge.save(snapshot, directoryURL: snapshotDirectoryURL)
        onSnapshotUpdated?(snapshot)
    }
}
