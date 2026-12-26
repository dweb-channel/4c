import CCCCCompanionCore
import SwiftUI

/// iOS 伴侣客户端根视图：整合收件箱、详情 Sheet、QR 配对、Host 管理、生物识别锁、角标/小组件同步与瞬时反馈胶囊。
public struct CompanionRootView: View {
    @Bindable var store: CompanionStore
    @Bindable var pushManager: WakePushManager
    @State private var biometric = BiometricAuthService()
    @State private var liveActivity = LiveActivityCoordinator()
    @State private var networkPath = NetworkPathCoordinator()
    @State private var updateChecker = AppUpdateChecker()
    @State private var hasBootstrappedSession = false

    private struct PairingSheetSession: Identifiable {
        let id = UUID()
        let initialPayload: String?
    }

    @State private var selectedRow: InboxRowModel?
    @State private var selectedGroupChat: GroupSummary?
    @State private var isShowingHosts = false
    @State private var pairingSession: PairingSheetSession?

    @Environment(\.scenePhase) private var scenePhase

    public init(store: CompanionStore, pushManager: WakePushManager) {
        self.store = store
        self.pushManager = pushManager
    }

    public var body: some View {
        ZStack(alignment: .bottom) {
            NavigationStack {
                NeedsYouInboxView(
                    store: store,
                    updateChecker: updateChecker,
                    onSelectRow: { row in
                        selectedRow = row
                    },
                    onSelectGroup: { group in
                        selectedGroupChat = group
                    },
                    onOpenHosts: {
                        isShowingHosts = true
                    },
                    onOpenPairing: {
                        pairingSession = PairingSheetSession(initialPayload: nil)
                    }
                )
            }
            .tint(CompanionTheme.accentCharcoal)

            if let banner = store.banner {
                feedbackPill(banner)
                    .padding(.horizontal, CompanionTheme.Spacing.md)
                    .padding(.bottom, CompanionTheme.Spacing.md)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            if biometric.isLockEnabled && !biometric.isUnlocked {
                BiometricLockOverlay(biometric: biometric)
            }
        }
        .animation(CompanionMotion.smooth, value: store.banner?.id)
        .animation(CompanionMotion.smooth, value: biometric.isUnlocked)
        .environment(\.locale, store.resolvedLocale)
        .sheet(item: $selectedRow) { row in
            ActionDetailSheet(
                row: row,
                store: store,
                onOpenGroupChat: { group in
                    selectedRow = nil
                    Task { @MainActor in
                        try? await Task.sleep(for: .milliseconds(220))
                        selectedGroupChat = group
                    }
                }
            )
                .environment(\.locale, store.resolvedLocale)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
        }
        .sheet(item: $selectedGroupChat) { group in
            GroupChatSheet(group: group, store: store)
                .environment(\.locale, store.resolvedLocale)
                .presentationDetents([.large])
                .presentationDragIndicator(.visible)
        }
        .sheet(isPresented: $isShowingHosts) {
            HostsManagementView(
                store: store,
                biometric: biometric,
                pushManager: pushManager,
                updateChecker: updateChecker,
                onOpenPairing: {
                    pairingSession = PairingSheetSession(initialPayload: nil)
                }
            )
            .environment(\.locale, store.resolvedLocale)
            .presentationDetents([.large])
        }
        .sheet(item: $pairingSession) { session in
            PairingView(store: store, initialRawPayload: session.initialPayload)
                .environment(\.locale, store.resolvedLocale)
                .presentationDetents([.large])
        }
        .onOpenURL { url in
            guard let link = CompanionDeepLink.parse(url) else { return }
            switch link {
            case .pair(let rawURL):
                isShowingHosts = false
                selectedRow = nil
                pairingSession = PairingSheetSession(initialPayload: rawURL)
            case .item(let hostId, let groupId, let itemId):
                isShowingHosts = false
                pairingSession = nil
                Task {
                    await openNotificationTarget(
                        NotificationRouteTarget(hostId: hostId, groupId: groupId, itemId: itemId)
                    )
                }
            case .inbox:
                isShowingHosts = false
                pairingSession = nil
                selectedRow = nil
            }
        }
        .onChange(of: pushManager.pendingRouteTarget?.id) { _, _ in
            guard let target = pushManager.consumePendingRouteTarget() else { return }
            Task { await openNotificationTarget(target) }
        }
        .task {
            let manager = pushManager
            let companionStore = store
            let coordinator = liveActivity
            manager.configure(store: companionStore)
            companionStore.onLanguageChanged = { [weak manager] _ in
                manager?.refreshInteractiveCategories()
            }
            companionStore.onSnapshotUpdated = { [weak manager] snapshot in
                manager?.syncBadge(count: snapshot.totalNeedsYouCount)
                coordinator.sync(with: snapshot)
            }
            companionStore.onNeedsYouItemsAppeared = { [weak manager, weak companionStore] newRows in
                guard let companionStore else { return }
                let badge = companionStore.totalNeedsYouCount
                for row in newRows.prefix(2) {
                    manager?.postLocalNotification(for: row, badgeCount: badge)
                }
            }
            companionStore.onHostPaired = { [weak manager] host in
                manager?.registerTokenForHost(host)
            }
            await companionStore.bootstrap()
            hasBootstrappedSession = true
            networkPath.start { [weak companionStore] in
                await companionStore?.resumeLiveSync()
            }
            if let target = manager.consumePendingRouteTarget() {
                await openNotificationTarget(target)
            }
            await updateChecker.checkIfNeeded()
        }
        .onChange(of: scenePhase) { _, newPhase in
            switch newPhase {
            case .active:
                guard hasBootstrappedSession else { return }
                let companionStore = store
                networkPath.start { [weak companionStore] in
                    await companionStore?.resumeLiveSync()
                }
                Task {
                    await companionStore.resumeLiveSync()
                }
                Task {
                    await updateChecker.checkIfNeeded()
                }
            case .background:
                networkPath.stop()
                biometric.lockIfNeeded()
                let companionStore = store
                Task {
                    await companionStore.stopLiveSync()
                }
            default:
                break
            }
        }
    }

    private func openNotificationTarget(_ target: NotificationRouteTarget) async {
        if let row = store.resolveRow(hostId: target.hostId, groupId: target.groupId, itemId: target.itemId) {
            selectedRow = row
            return
        }
        await store.refreshAll()
        if let row = store.resolveRow(hostId: target.hostId, groupId: target.groupId, itemId: target.itemId) {
            selectedRow = row
        }
    }

    private func feedbackPill(_ banner: FeedbackBanner) -> some View {
        HStack(alignment: .center, spacing: 8) {
            Circle()
                .fill(toneColor(banner.tone))
                .frame(width: 7, height: 7)
            Text(banner.message)
                .font(.footnote.weight(.medium))
                .foregroundStyle(CompanionTheme.inkInverse)
                .lineLimit(3)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .fill(CompanionTheme.accentCharcoal)
                .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
        )
        .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .onTapGesture {
            store.dismissBanner()
        }
    }

    private func toneColor(_ tone: FeedbackBanner.Tone) -> Color {
        switch tone {
        case .neutral: return CompanionTheme.inkInverse.opacity(0.75)
        case .success: return CompanionTheme.settledEmerald
        case .warning: return CompanionTheme.approvalAmber
        case .error: return CompanionTheme.errorCrimson
        }
    }
}
