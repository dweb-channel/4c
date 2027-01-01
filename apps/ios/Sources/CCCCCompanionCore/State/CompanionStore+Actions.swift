import Foundation

@MainActor
extension CompanionStore {
    // MARK: - One-Tap Actions & Offline Queue

    @discardableResult
    public func approve(item: NeedsYouItem, note: String? = nil) async -> Bool {
        let action = OfflineAction(
            hostId: item.hostId,
            groupId: item.groupId,
            targetItemId: item.id,
            payload: .approve(
                actorId: item.actorId,
                approvalId: item.approvalId,
                generation: item.generation,
                interactionKind: item.interactionKind,
                sourceEventId: item.sourceEventId,
                note: note
            )
        )
        let accepted = await submitAction(action, successMessage: L10n.t("banner.approved"))
        if accepted { clearDraft(for: item.id) }
        return accepted
    }

    @discardableResult
    public func deny(item: NeedsYouItem, reason: String? = nil) async -> Bool {
        let action = OfflineAction(
            hostId: item.hostId,
            groupId: item.groupId,
            targetItemId: item.id,
            payload: .deny(
                actorId: item.actorId,
                approvalId: item.approvalId,
                generation: item.generation,
                interactionKind: item.interactionKind,
                sourceEventId: item.sourceEventId,
                reason: reason
            )
        )
        let accepted = await submitAction(action, successMessage: L10n.t("banner.denied"))
        if accepted { clearDraft(for: item.id) }
        return accepted
    }

    @discardableResult
    public func selectOption(item: NeedsYouItem, option: QuickOption, note: String? = nil) async -> Bool {
        let action = OfflineAction(
            hostId: item.hostId,
            groupId: item.groupId,
            targetItemId: item.id,
            payload: .selectOption(
                sourceEventId: item.sourceEventId,
                optionId: option.id,
                note: note
            )
        )
        let accepted = await submitAction(action, successMessage: L10n.f("banner.sent_option", option.label))
        if accepted { clearDraft(for: item.id) }
        return accepted
    }

    @discardableResult
    public func reply(to item: NeedsYouItem, text: String) async -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }
        let action = OfflineAction(
            hostId: item.hostId,
            groupId: item.groupId,
            targetItemId: item.id,
            payload: .reply(
                sourceEventId: item.sourceEventId,
                actorId: item.actorId,
                text: trimmed
            )
        )
        let accepted = await submitAction(action, successMessage: L10n.t("banner.reply_sent"))
        if accepted { clearDraft(for: item.id) }
        return accepted
    }

    /// 主动向指定主机的某个工作组发送新消息（支持 `@foreman` / `@all` / 指定成员 ID，复用幂等离线队列与按群草稿）。
    @discardableResult
    public func sendGroupMessage(
        hostId: String,
        groupId: String,
        recipient: String,
        text: String
    ) async -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }
        let draftKey = Self.groupChatDraftKey(hostId: hostId, groupId: groupId)
        let threadKey = "\(hostId)::\(groupId)"
        guard let host = chatHost(hostId: hostId, groupId: groupId), host.hasScope(.reply),
              sendingChats.insert(threadKey).inserted else { return false }
        defer { sendingChats.remove(threadKey) }
        // Take only the draft being submitted. A later receipt cannot distinguish
        // two successive drafts with identical text.
        if draft(for: draftKey).trimmingCharacters(in: .whitespacesAndNewlines) == trimmed {
            clearDraft(for: draftKey)
        }
        recentChats.removeValue(forKey: threadKey)
        let optimisticId = "local_\(UUID().uuidString.lowercased())"
        let optimisticMessage = ThreadMessage(
            id: optimisticId,
            sender: "user",
            isUser: true,
            text: trimmed,
            timestamp: ISO8601DateParser.format()
        )
        var existing = threadMessagesByKey[threadKey] ?? []
        existing.append(optimisticMessage)
        threadMessagesByKey[threadKey] = existing

        let action = OfflineAction(
            hostId: hostId,
            groupId: groupId,
            targetItemId: draftKey,
            payload: .reply(
                sourceEventId: nil,
                actorId: recipient.trimmingCharacters(in: .whitespacesAndNewlines),
                text: trimmed
            )
        )
        let accepted = await submitAction(action, successMessage: L10n.t("banner.message_sent"))
        if accepted {
            // Acknowledgement unlocks the composer. A slower history reply must never
            // replace another message sent in the meantime.
            Task { [weak self] in
                guard let self, self.threadMessagesByKey[threadKey]?.last?.id == optimisticId else { return }
                await self.loadGroupContextIfNeeded(hostId: hostId, groupId: groupId, limit: 24,
                                                    force: true, silent: true, preserving: optimisticMessage)
            }
        } else {
            threadMessagesByKey[threadKey]?.removeAll { $0.id == optimisticId }
            if draft(for: draftKey).isEmpty, chatHost(hostId: hostId, groupId: groupId)?.deviceId == host.deviceId {
                saveDraft(text, for: draftKey)
            }
        }
        return accepted
    }

    public static func groupChatDraftKey(hostId: String, groupId: String) -> String {
        "\(hostId)::\(groupId)::group_chat"
    }

    /// 标记指定条目已读（安全幂等，直接透传至后端 `inbox/user/read`）。
    public func markRead(item: NeedsYouItem) async {
        guard let host = hosts.first(where: { $0.hostId == item.hostId }),
              let eventId = item.sourceEventId ?? item.resolutionEventId,
              !eventId.isEmpty
        else { return }
        do {
            try await adapter.markRead(host: host, groupId: item.groupId, eventId: eventId)
            optimisticallyResolvedIds.insert(item.id)
            if let refreshed = try? await adapter.fetchNeedsYou(host: host) {
                summaries[host.hostId] = refreshed
            }
            publishWidgetSnapshot()
        } catch {
            showBanner(error.localizedDescription, tone: .warning)
        }
    }

    /// 主动或针对失效提问方废弃待回复请求（幂等安全，不塞离线队列）。
    @discardableResult
    public func dismissReplyRequest(item: NeedsYouItem) async -> Bool {
        guard item.kind == .waitingReply,
              !dismissingItemIds.contains(item.id),
              let host = hosts.first(where: { $0.hostId == item.hostId }),
              let sourceEventId = item.sourceEventId,
              !sourceEventId.isEmpty
        else {
            return false
        }

        dismissingItemIds.insert(item.id)
        defer { dismissingItemIds.remove(item.id) }

        do {
            try await adapter.cancelReplyRequest(
                host: host,
                groupId: item.groupId,
                sourceEventId: sourceEventId
            )
            completeDismissal(for: item, host: host)
            return true
        } catch let error as ClientCoreError where error.isRequestAlreadyClosed {
            // 服务端已关闭视为幂等成功，立即从列表清掉幽灵卡片
            completeDismissal(for: item, host: host)
            return true
        } catch let error as ClientCoreError where error.normalizedServerCode == "scope_denied" {
            showBanner(L10n.t("error.dismiss_host_outdated"), tone: .warning)
            return false
        } catch {
            showBanner(error.localizedDescription, tone: .error)
            return false
        }
    }

    private func completeDismissal(for item: NeedsYouItem, host: HostRecord) {
        optimisticallyResolvedIds.insert(item.id)
        staleRequesterItemIds.remove(item.id)
        clearDraft(for: item.id)
        showBanner(L10n.t("banner.request_dismissed"), tone: .success)
        publishWidgetSnapshot()
        Task { [weak self] in
            guard let self else { return }
            if let refreshed = try? await self.adapter.fetchNeedsYou(host: host) {
                self.summaries[host.hostId] = refreshed
                let stillActive = Set(self.allRows(for: .needsYou).map(\.id))
                self.staleRequesterItemIds.formIntersection(stillActive)
                self.publishWidgetSnapshot()
            }
        }
    }

    /// 支持从系统交互通知栏直接触发审批/回复（无需先切进详情页）。
    public func handleNotificationAction(
        actionIdentifier: String,
        userInfo: [String: String],
        replyText: String? = nil
    ) async {
        guard let hostId = userInfo[CompanionNotificationIdentifiers.userInfoHostId],
              let groupId = userInfo[CompanionNotificationIdentifiers.userInfoGroupId]
        else { return }

        let actorId = userInfo[CompanionNotificationIdentifiers.userInfoActorId] ?? "assistant"
        let itemId = userInfo[CompanionNotificationIdentifiers.userInfoItemId] ?? "\(hostId)::\(groupId)"
        let eventId = userInfo[CompanionNotificationIdentifiers.userInfoEventId]
        let approvalId = userInfo[CompanionNotificationIdentifiers.userInfoApprovalId]

        let payload: OfflineActionPayload?
        switch actionIdentifier {
        case CompanionNotificationIdentifiers.approveAction:
            payload = .approve(
                actorId: actorId,
                approvalId: approvalId,
                generation: userInfo[CompanionNotificationIdentifiers.userInfoGeneration],
                interactionKind: userInfo[CompanionNotificationIdentifiers.userInfoInteractionKind],
                sourceEventId: eventId,
                note: nil
            )
        case CompanionNotificationIdentifiers.denyAction:
            payload = .deny(
                actorId: actorId,
                approvalId: approvalId,
                generation: userInfo[CompanionNotificationIdentifiers.userInfoGeneration],
                interactionKind: userInfo[CompanionNotificationIdentifiers.userInfoInteractionKind],
                sourceEventId: eventId,
                reason: nil
            )
        case CompanionNotificationIdentifiers.quickReplyAction:
            if let replyText, !replyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                payload = .reply(
                    sourceEventId: eventId,
                    actorId: actorId,
                    text: replyText.trimmingCharacters(in: .whitespacesAndNewlines)
                )
            } else {
                payload = nil
            }
        default:
            payload = nil
        }

        guard let payload else { return }
        let action = OfflineAction(
            hostId: hostId,
            groupId: groupId,
            targetItemId: itemId,
            payload: payload
        )
        _ = await submitAction(action, successMessage: L10n.t("banner.action_synced"))
    }

    @discardableResult
    private func submitAction(_ action: OfflineAction, successMessage: String) async -> Bool {
        // Rust 核心自带 SQLite 离线幂等队列：直接提交并以 Rust 返回的 `.done` / `.pending` / `.failed` 为唯一真值，
        // 避免双套队列错位与离线时误弹绿色成功提示。
        if adapter.managesOfflineQueue,
           let host = hosts.first(where: { $0.hostId == action.hostId }),
           !host.isDemo
        {
            let groupPost = action.targetItemId == Self.groupChatDraftKey(hostId: action.hostId, groupId: action.groupId)
            submittedActionTargets[action.idempotencyKey] = action.targetItemId
            if !groupPost {
                optimisticallyResolvedIds.insert(action.targetItemId)
                publishWidgetSnapshot()
            }
            do {
                let receipt = try await adapter.executeAction(action, host: host)
                if let rustActionId = receipt.receipt.objectValue?["action_id"]?.stringValue, !rustActionId.isEmpty {
                    submittedActionTargets[rustActionId] = action.targetItemId
                }
                await reloadPendingOfflineActions()
                if receipt.isQueued {
                    showBanner(L10n.t("banner.queued_offline"), tone: .warning)
                } else {
                    submittedActionTargets.removeValue(forKey: action.idempotencyKey)
                    showBanner(successMessage, tone: .success)
                    if !groupPost, let refreshed = try? await adapter.fetchNeedsYou(host: host) {
                        summaries[host.hostId] = refreshed
                    }
                }
                if !groupPost { publishWidgetSnapshot() }
                return true
            } catch {
                optimisticallyResolvedIds.remove(action.targetItemId)
                submittedActionTargets.removeValue(forKey: action.idempotencyKey)
                await reloadPendingOfflineActions()
                handleActionFailure(error, targetItemId: action.targetItemId, host: host)
                if !groupPost { publishWidgetSnapshot() }
                return false
            }
        }

        // 纯 HTTP / Demo 模式：经 Swift 本地持久化队列（自带 idempotencyKey）投递
        optimisticallyResolvedIds.insert(action.targetItemId)
        pendingOfflineActions = await offlineQueue.enqueue(action)
        publishWidgetSnapshot()

        let report = await flushOfflineQueue(silent: true)
        if report.deliveredKeys.contains(action.idempotencyKey) {
            showBanner(successMessage, tone: .success)
            if let host = hosts.first(where: { $0.hostId == action.hostId }),
               let refreshed = try? await adapter.fetchNeedsYou(host: host)
            {
                summaries[host.hostId] = refreshed
                publishWidgetSnapshot()
            }
            return true
        } else if report.failedKeys.contains(action.idempotencyKey) {
            optimisticallyResolvedIds.remove(action.targetItemId)
            let reason = pendingOfflineActions
                .first(where: { $0.idempotencyKey == action.idempotencyKey })?
                .lastError ?? L10n.t("banner.action_rejected")
            let mappedError = ClientCoreError.serverRejected(statusCode: 400, code: nil, message: reason)
            let host = hosts.first(where: { $0.hostId == action.hostId })
            handleActionFailure(mappedError, targetItemId: action.targetItemId, host: host)
            publishWidgetSnapshot()
            return false
        } else {
            showBanner(L10n.t("banner.queued_offline"), tone: .warning)
            return true
        }
    }

    /// 统一处理动作被服务端拒绝后的体验收敛：
    /// - 已答复/关闭：自动静默刷新清掉幽灵卡片；
    /// - 原提问者失效：标记为可就地一键废弃并弹出三语友好提示；
    /// - 其余拒绝：展示本地化后的友好提示。
    private func handleActionFailure(_ error: any Error, targetItemId: String, host: HostRecord?) {
        if let coreError = error as? ClientCoreError {
            if coreError.isRequestAlreadyClosed {
                staleRequesterItemIds.remove(targetItemId)
                showBanner(coreError.localizedDescription, tone: .neutral)
                if let host {
                    Task { [weak self] in
                        guard let self else { return }
                        if let refreshed = try? await self.adapter.fetchNeedsYou(host: host) {
                            self.summaries[host.hostId] = refreshed
                            self.publishWidgetSnapshot()
                        }
                    }
                }
                return
            }
            if coreError.isStaleRequesterError {
                staleRequesterItemIds.insert(targetItemId)
            }
        }
        showBanner(error.localizedDescription, tone: .error)
    }

    @discardableResult
    public func flushOfflineQueue(silent: Bool = false) async -> QueueFlushReport {
        let hasOnlyManagedHosts = adapter.managesOfflineQueue && !hosts.contains(where: \.isDemo)
        if hasOnlyManagedHosts {
            let beforeCount = pendingOfflineActions.filter { $0.status == .pending }.count
            let outcomes = await adapter.refreshAllHosts(hosts)
            await applyRefreshOutcomes(outcomes)
            await reloadPendingOfflineActions()
            let afterPending = pendingOfflineActions.filter { $0.status == .pending }.count
            let failedKeys = pendingOfflineActions
                .filter { $0.status == .failed }
                .map(\.idempotencyKey)
            let deliveredCount = max(0, beforeCount - afterPending)
            if !silent {
                if deliveredCount > 0 {
                    showBanner(L10n.f("banner.synced_queued", deliveredCount), tone: .success)
                } else if !failedKeys.isEmpty {
                    showBanner(L10n.t("banner.queued_attention"), tone: .error)
                }
            }
            return QueueFlushReport(
                deliveredKeys: [],
                retriedKeys: pendingOfflineActions.filter { $0.status == .pending }.map(\.idempotencyKey),
                failedKeys: failedKeys,
                remainingCount: pendingOfflineActions.count
            )
        }

        let hostMap = Dictionary(uniqueKeysWithValues: hosts.map { ($0.hostId, $0) })
        let report = await offlineQueue.flush(hostsById: hostMap) { [adapter] action, host in
            try await adapter.executeAction(action, host: host)
        }
        pendingOfflineActions = await offlineQueue.pendingActions()
        if !silent {
            if !report.deliveredKeys.isEmpty {
                showBanner(L10n.f("banner.synced_queued", report.deliveredKeys.count), tone: .success)
            } else if !report.failedKeys.isEmpty {
                showBanner(L10n.t("banner.queued_attention"), tone: .error)
            }
        }
        return report
    }

    public func discardOfflineAction(idempotencyKey: String) async {
        if let action = pendingOfflineActions.first(where: { $0.idempotencyKey == idempotencyKey }) {
            let mappedTarget = submittedActionTargets.removeValue(forKey: idempotencyKey)
            optimisticallyResolvedIds.remove(action.targetItemId)
            if let mappedTarget {
                optimisticallyResolvedIds.remove(mappedTarget)
            }
            // 兼容冷启动后内存映射已清空的场景：按语义字段反查并恢复对应条目的乐观完成状态
            if let summary = summaries[action.hostId] {
                for item in summary.items where Self.offlineActionMatches(action, item: item, mappedTargetId: mappedTarget) {
                    optimisticallyResolvedIds.remove(item.id)
                }
            }
            if adapter.managesOfflineQueue {
                _ = await adapter.discardManagedAction(hostId: action.hostId, actionId: idempotencyKey)
                await reloadPendingOfflineActions()
                publishWidgetSnapshot()
                return
            }
        }
        pendingOfflineActions = await offlineQueue.remove(idempotencyKey: idempotencyKey)
        publishWidgetSnapshot()
    }
}
