import Foundation
import Observation

/// 跨 Host 首页列表渲染模型（携带 Host 名称与组标题，避免列表滚动时重复查找）。
public struct InboxRowModel: Sendable, Hashable, Identifiable {
    public let item: NeedsYouItem
    public let hostName: String
    public let groupTitle: String
    public let hasPendingOfflineAction: Bool
    public let hasDraft: Bool

    public init(
        item: NeedsYouItem,
        hostName: String,
        groupTitle: String,
        hasPendingOfflineAction: Bool = false,
        hasDraft: Bool = false
    ) {
        self.item = item
        self.hostName = hostName
        self.groupTitle = groupTitle
        self.hasPendingOfflineAction = hasPendingOfflineAction
        self.hasDraft = hasDraft
    }

    public var id: String { item.id }
}

/// 顶部瞬时反馈胶囊消息。
public struct FeedbackBanner: Sendable, Equatable, Identifiable {
    public enum Tone: Sendable, Equatable {
        case neutral
        case success
        case warning
        case error
    }

    public let id: String
    public let message: String
    public let tone: Tone

    public init(id: String = UUID().uuidString, message: String, tone: Tone = .neutral) {
        self.id = id
        self.message = message
        self.tone = tone
    }
}

/// 伴侣客户端单一状态源：
/// - 跨 Host 并发拉取 `NeedsYouSummary`，单 Host 离线/撤销完全隔离；
/// - 将所有条目整理为 `Needs you` / `Working` / `Settled` 三个核心分区；
/// - 支持顶部 Host/Group 筛选与全文搜索；
/// - 一键操作先乐观更新，再经由 `OfflineActionQueue` 幂等投递，断网自动保留并在重连后冲刷；
/// - 每次刷新同步写入 `SharedSnapshotBridge` 与触发外部角标/Live Activity 回调。
@MainActor
@Observable
public final class CompanionStore {
    // MARK: - Observable State

    public internal(set) var hosts: [HostRecord] = []
    /// 本机的主机列表是否已读完；读完前 `hosts` 为空不代表没有主机。
    public private(set) var hasLoadedHosts = false
    public internal(set) var hostStates: [String: HostConnectionState] = [:]
    public internal(set) var summaries: [String: NeedsYouSummary] = [:]
    public internal(set) var pendingOfflineActions: [OfflineAction] = []
    public internal(set) var isRefreshing: Bool = false
    public internal(set) var lastUpdatedAt: Date?
    public internal(set) var banner: FeedbackBanner?
    public var language: CompanionLanguage = CompanionLanguagePreference.current() {
        didSet {
            CompanionLanguagePreference.set(language)
            onLanguageChanged?(language)
            publishWidgetSnapshot()
        }
    }

    public var resolvedLocale: Locale {
        language.locale
    }

    // 筛选与搜索
    public var selectedHostId: String? = nil
    public var searchQuery: String = ""
    var dismissedErrors: [String: [String: String]] = [:]
    var archivedGroupIdsByHost: [String: Set<String>] = [:]

    // 按需懒加载的群聊上下文缓存（仅在打开详情展开时填充）
    public internal(set) var threadMessagesByKey: [String: [ThreadMessage]] = [:]
    public internal(set) var loadingThreadKeys: Set<String> = []
    var cachedGroups: [String: [GroupNeedsYouCounts]] = [:]
    @ObservationIgnored private var initialRead: Task<Void, Never>?
    @ObservationIgnored var openChat: GroupSummary?
    @ObservationIgnored var chatRefresh: Task<Void, Never>?
    @ObservationIgnored var threadReads: [String: (limit: Int, task: Task<Void, Never>)] = [:]
    @ObservationIgnored var recentChats: [String: ContinuousClock.Instant] = [:]
    @ObservationIgnored var chatOrder: [String] = []
    @ObservationIgnored var sendingChats: Set<String> = []
    public private(set) var retryingHostIds: Set<String> = []
    /// 记录后端已明确返回 `requester_unknown` / `requester_unavailable` 的待回复条目，供 UI 就地露出「废弃」一键入口。
    public internal(set) var staleRequesterItemIds: Set<String> = []
    /// 正在执行废弃操作的条目 ID（防止重复提交）。
    public internal(set) var dismissingItemIds: Set<String> = []
    // 按条目 ID 自动持久化的未发送回复草稿（防切页/误下滑丢失）
    public internal(set) var draftsByItemId: [String: String] = [:]
    @ObservationIgnored var pendingDrafts: [String: String] = [:]
    @ObservationIgnored private var draftSave: Task<Void, Never>?
    @ObservationIgnored private var liveRefresh: Task<Void, Never>?
    @ObservationIgnored private var liveRefreshPending = false
    // 按群记住上次选中的收件人
    @ObservationIgnored var lastRecipientByGroupKey: [String: String] = [:]
    // 用户自定义主机别名（合并 Rust 托管主机时保留，避免重启被覆盖）
    @ObservationIgnored var hostAliasesById: [String: String] = [:]

    // 本地乐观完成的条目（减少操作后等待网络往返的迟滞感）
    var optimisticallyResolvedIds: Set<String> = []
    // 记录本地已提交的动作 idempotencyKey/actionId → 对应 NeedsYouItem.id，保证 Rust 队列与列表行 1:1 对应
    @ObservationIgnored var submittedActionTargets: [String: String] = [:]

    // 外部集成回调（用于主 App 同步系统角标、Widget 刷新、Live Activity 与新配对 Host 补报 APNs）
    @ObservationIgnored public var onSnapshotUpdated: ((CompanionWidgetSnapshot) -> Void)?
    @ObservationIgnored public var onNeedsYouItemsAppeared: (([InboxRowModel]) -> Void)?
    @ObservationIgnored public var onHostPaired: ((HostRecord) -> Void)?
    @ObservationIgnored public var onLanguageChanged: ((CompanionLanguage) -> Void)?

    /// 指示底层是否启用每 Host 独立 Ed25519 密钥（Rust `cccc-client-core` 模式）。
    public var usesPerHostDeviceKeys: Bool {
        adapter.usesPerHostDeviceKeys
    }

    // MARK: - Dependencies

    @ObservationIgnored let adapter: CompositeClientAdapter
    @ObservationIgnored let hostStore: HostStore
    @ObservationIgnored let identityStore: DeviceIdentityStore
    @ObservationIgnored let offlineQueue: OfflineActionQueue
    @ObservationIgnored let preferencesStore: CompanionPreferencesStore
    @ObservationIgnored let adminAuthStore: HostAdminAuthStore
    @ObservationIgnored let snapshotDirectoryURL: URL?
    @ObservationIgnored private let seedDemoIfEmpty: Bool
    @ObservationIgnored var notifiedQuotaWindows: [String: Date] = [:]
    @ObservationIgnored var knownNeedsYouIds: Set<String> = []
    @ObservationIgnored var hasCompletedInitialSync = false
    @ObservationIgnored private var hasBootstrapped = false

    public init(
        adapter: CompositeClientAdapter = CompositeClientAdapter(),
        hostStore: HostStore = HostStore(),
        identityStore: DeviceIdentityStore = DeviceIdentityStore(),
        offlineQueue: OfflineActionQueue = OfflineActionQueue(),
        adminAuthStore: HostAdminAuthStore = .shared,
        snapshotDirectoryURL: URL? = nil,
        seedDemoIfEmpty: Bool = true
    ) {
        self.adapter = adapter
        self.hostStore = hostStore
        self.identityStore = identityStore
        self.offlineQueue = offlineQueue
        self.adminAuthStore = adminAuthStore
        self.preferencesStore = CompanionPreferencesStore(directoryURL: snapshotDirectoryURL)
        self.snapshotDirectoryURL = snapshotDirectoryURL
        self.seedDemoIfEmpty = seedDemoIfEmpty
    }

    // MARK: - Lifecycle

    /// 供后台交互通知冷启动调用，确保 hosts 与托管队列在执行动作前已就绪。
    public func ensureBootstrapped() async {
        guard !hasBootstrapped else { return }
        if let initialRead {
            await initialRead.value
            return
        }
        let task = Task { await self.loadInitialHostsAndQueue() }
        initialRead = task
        await task.value
        initialRead = nil
    }

    private func loadInitialHostsAndQueue() async {
        hostAliasesById = preferencesStore.loadHostAliases()
        lastRecipientByGroupKey = preferencesStore.loadLastRecipients()
        draftsByItemId = preferencesStore.loadDrafts()

        var storedHosts = await hostStore.loadHosts()
        if let managedHosts = await adapter.loadManagedHosts(), !managedHosts.isEmpty {
            let existingById = Dictionary(uniqueKeysWithValues: storedHosts.map { ($0.hostId, $0) })
            let mergedReal = managedHosts.map { managed -> HostRecord in
                var record = managed
                if let existing = existingById[managed.hostId] {
                    if !existing.hostPublicKey.isEmpty {
                        record.hostPublicKey = existing.hostPublicKey
                    }
                    if !existing.deviceName.isEmpty {
                        record.deviceName = existing.deviceName
                    }
                }
                if let alias = hostAliasesById[managed.hostId], !alias.isEmpty {
                    record.displayName = alias
                }
                return record
            }
            storedHosts = mergedReal
            await hostStore.markDemoHostsRetired()
            try? await hostStore.saveHosts(storedHosts)
        } else {
            for idx in storedHosts.indices {
                if let alias = hostAliasesById[storedHosts[idx].hostId], !alias.isEmpty {
                    storedHosts[idx].displayName = alias
                }
            }
        }
        let demoRetired = await hostStore.hasRetiredDemoHosts()
        if storedHosts.isEmpty && seedDemoIfEmpty && !demoRetired {
            storedHosts = PreviewClientAdapter.sampleHosts()
            try? await hostStore.saveHosts(storedHosts)
        }
        for host in storedHosts where host.isRevoked { try? await adminAuthStore.clear(hostID: host.hostId) }
        hosts = storedHosts
        hasLoadedHosts = true
        dismissedErrors = preferencesStore.loadDismissedErrors()
        archivedGroupIdsByHost = preferencesStore.loadArchivedGroups()
        await reloadPendingOfflineActions()
        hasBootstrapped = true
    }

    // MARK: - Draft, Recipient & Host Alias Persistence

    public func draft(for itemId: String) -> String {
        pendingDrafts[itemId] ?? draftsByItemId[itemId] ?? ""
    }

    /// Keep keystrokes local until a pause. Explicit saves and sends still take effect immediately.
    public func editDraft(_ text: String, for itemId: String) {
        pendingDrafts[itemId] = text
        draftSave?.cancel()
        draftSave = Task { [weak self] in
            do { try await Task.sleep(for: .milliseconds(350)) } catch { return }
            guard !Task.isCancelled else { return }
            self?.flushDrafts()
        }
    }

    public func flushDrafts() {
        guard !pendingDrafts.isEmpty else { return }
        draftSave?.cancel()
        draftSave = nil
        var saved = draftsByItemId
        for (key, text) in pendingDrafts {
            saved[key] = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : text
        }
        pendingDrafts.removeAll()
        guard saved != draftsByItemId else { return }
        draftsByItemId = saved
        preferencesStore.saveDrafts(saved)
    }

    public func saveDraft(_ text: String, for itemId: String) {
        pendingDrafts.removeValue(forKey: itemId)
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            if draftsByItemId.removeValue(forKey: itemId) != nil {
                preferencesStore.saveDrafts(draftsByItemId)
            }
            return
        }
        if draftsByItemId[itemId] != text {
            draftsByItemId[itemId] = text
            preferencesStore.saveDrafts(draftsByItemId)
        }
    }

    public func clearDraft(for itemId: String) {
        pendingDrafts.removeValue(forKey: itemId)
        if draftsByItemId.removeValue(forKey: itemId) != nil {
            preferencesStore.saveDrafts(draftsByItemId)
        }
    }

    public func lastRecipient(forHostId hostId: String, groupId: String) -> String {
        let key = "\(hostId)::\(groupId)"
        let stored = lastRecipientByGroupKey[key]?.trimmingCharacters(in: .whitespacesAndNewlines)
        return (stored?.isEmpty == false) ? stored! : "@foreman"
    }

    public func saveLastRecipient(_ recipient: String, forHostId hostId: String, groupId: String) {
        let cleaned = recipient.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty else { return }
        let key = "\(hostId)::\(groupId)"
        if lastRecipientByGroupKey[key] != cleaned {
            lastRecipientByGroupKey[key] = cleaned
            preferencesStore.saveLastRecipients(lastRecipientByGroupKey)
        }
    }

    /// 重命名主机显示名并持久化至别名表（重连或重启合并 Rust 托管主机时保持生效）。
    public func renameHost(_ host: HostRecord, displayName: String) async {
        let trimmed = displayName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              let idx = hosts.firstIndex(where: { $0.hostId == host.hostId })
        else { return }
        hosts[idx].displayName = trimmed
        hostAliasesById[host.hostId] = trimmed
        preferencesStore.saveHostAliases(hostAliasesById)
        try? await hostStore.saveHosts(hosts)
        publishWidgetSnapshot()
        showBanner(L10n.f("banner.host_renamed", trimmed), tone: .success)
    }

    public func bootstrap() async {
        await ensureBootstrapped()
        // Let the user navigate from cached group names while the first network read runs.
        // Old approval requests must never become actionable through this preview.
        if !hasCompletedInitialSync, let cached = await adapter.cachedRefreshOutcomes(for: hosts) {
            for item in cached where item.connectionState != .revoked && summaries[item.hostId] == nil {
                guard let host = hosts.first(where: { $0.hostId == item.hostId && !$0.isRevoked }),
                      host.hasScope(.read), let summary = item.summary, summary.hostId == host.hostId else { continue }
                cachedGroups[item.hostId] = summary.groups.filter {
                    host.allowedGroups.isEmpty || host.allowedGroups.contains($0.groupId)
                }
            }
        }
        await adapter.setOnLiveEvent { [weak self] change in
            Task { @MainActor [weak self] in self?.receive(change) }
        }
        await refreshAll()
        await adapter.startLiveSync()
    }

    /// 前台恢复或网络路径切换后重建实时流并同步最新状态，防止 iOS 后台挂起 TCP 后 SSE 假死断流。
    public func resumeLiveSync() async {
        await ensureBootstrapped()
        recentChats.removeAll()
        await refreshAll()
        await adapter.startLiveSync()
    }

    public func stopLiveSync() async {
        chatRefresh?.cancel()
        chatRefresh = nil
        liveRefresh?.cancel()
        liveRefresh = nil
        liveRefreshPending = false
        await adapter.stopLiveSync()
    }

    private func receive(_ change: CompanionLiveChange) {
        switch change {
        case .inbox:
            scheduleLiveRefresh()
        case let .messages(hostId, groupId):
            recentChats.removeValue(forKey: "\(hostId)::\(groupId)")
            if openChat?.hostId == hostId && openChat?.groupId == groupId { scheduleChatRefresh() }
        case .resync:
            recentChats.removeAll()
            scheduleLiveRefresh()
            scheduleChatRefresh()
        }
    }

    // Core events announce changes to a complete snapshot. Read once per burst, including
    // another pass if an event arrived while the previous read was in flight.
    private func scheduleLiveRefresh() {
        liveRefreshPending = true
        guard liveRefresh == nil else { return }
        liveRefresh = Task { [weak self] in
            while let self, self.liveRefreshPending {
                do { try await Task.sleep(for: .milliseconds(120)) } catch { return }
                self.liveRefreshPending = false
                await self.syncFromManagedCache()
                guard !Task.isCancelled else { return }
            }
            self?.liveRefresh = nil
        }
    }

    /// 供主机页对单台离线主机发起原地重试连接。
    public func retryHost(_ host: HostRecord) async {
        guard !retryingHostIds.contains(host.hostId), !host.isRevoked else { return }
        retryingHostIds.insert(host.hostId)
        hostStates[host.hostId] = .syncing
        defer { retryingHostIds.remove(host.hostId) }

        let outcomes = await adapter.refreshAllHosts([host])
        await applyRefreshOutcomes(outcomes)
        await reloadPendingOfflineActions()
    }

    /// 收到 Rust `CoreEvent`（SSE 实时推送/动作状态变更）时，直接从本地 SQLite 缓存无阻塞重投影 UI。
    public func syncFromManagedCache() async {
        guard let outcomes = await adapter.cachedRefreshOutcomes(for: hosts), !Task.isCancelled else {
            return
        }
        await applyRefreshOutcomes(outcomes)
        await reloadPendingOfflineActions()
    }

    func reloadPendingOfflineActions() async {
        if adapter.managesOfflineQueue,
           let managed = await adapter.loadManagedPendingActions(for: hosts)
        {
            if pendingOfflineActions != managed { pendingOfflineActions = managed }
        } else {
            let actions = await offlineQueue.pendingActions()
            if pendingOfflineActions != actions { pendingOfflineActions = actions }
        }
    }
}
