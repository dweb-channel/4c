import CCCCCompanionCore
import SwiftUI

/// iOS 伴侣客户端根视图：整合收件箱、详情 Sheet、QR 配对、Host 管理、生物识别锁、角标/小组件同步与瞬时反馈胶囊。
public struct CompanionRootView: View {
    @Bindable var store: CompanionStore
    @Bindable var pushManager: WakePushManager
    @State private var biometric = BiometricAuthService()
    @State private var liveActivity = LiveActivityCoordinator()

    @State private var selectedRow: InboxRowModel?
    @State private var isShowingHosts = false
    @State private var isShowingPairing = false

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
                    onSelectRow: { row in
                        selectedRow = row
                    },
                    onOpenHosts: {
                        isShowingHosts = true
                    },
                    onOpenPairing: {
                        isShowingPairing = true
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
            ActionDetailSheet(row: row, store: store)
                .environment(\.locale, store.resolvedLocale)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
        }
        .sheet(isPresented: $isShowingHosts) {
            HostsManagementView(
                store: store,
                biometric: biometric,
                pushManager: pushManager,
                onOpenPairing: {
                    isShowingPairing = true
                }
            )
            .environment(\.locale, store.resolvedLocale)
            .presentationDetents([.large])
        }
        .sheet(isPresented: $isShowingPairing) {
            PairingView(store: store)
                .environment(\.locale, store.resolvedLocale)
                .presentationDetents([.large])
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
        }
        .onChange(of: scenePhase) { _, newPhase in
            switch newPhase {
            case .active:
                Task {
                    await store.refreshAll()
                }
            case .background:
                biometric.lockIfNeeded()
            default:
                break
            }
        }
    }

    private func feedbackPill(_ banner: FeedbackBanner) -> some View {
        HStack(spacing: 8) {
            Circle()
                .fill(toneColor(banner.tone))
                .frame(width: 7, height: 7)
            Text(banner.message)
                .font(.footnote.weight(.medium))
                .foregroundStyle(CompanionTheme.inkInverse)
                .lineLimit(2)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(
            Capsule()
                .fill(CompanionTheme.accentCharcoal)
                .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
        )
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
