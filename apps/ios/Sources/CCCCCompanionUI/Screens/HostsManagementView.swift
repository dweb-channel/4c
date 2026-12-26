import CCCCCompanionCore
import SwiftUI

#if os(iOS)
import UIKit
#endif

/// Host 管理与安全设置页（纯正 Apple HIG 分组质感）：
/// - 顶部一行克制交代整体连接状态；
/// - 每个 Host 展示当前连接通道（`LAN Direct` / `Encrypted Relay` / `Offline` / `Revoked`）、只读 E2EE 指纹、
///   权限与设备标识，支持重命名、离线原因提示与原地重试、点击配置/清空远端中转与可选访问口令；
/// - 展示本机密钥说明、Face ID 锁开关、APNs wake-only 通知状态（被拒直达系统设置）、离线待同步队列与版本更新检查。
public struct HostsManagementView: View {
    @Bindable var store: CompanionStore
    @Bindable var biometric: BiometricAuthService
    @Bindable var pushManager: WakePushManager
    let updateChecker: AppUpdateChecker?
    let onOpenPairing: () -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var hostPendingRevoke: HostRecord?
    @State private var hostEditingRelay: HostRecord?
    @State private var hostRenaming: HostRecord?
    @State private var renameDraft: String = ""

    public init(
        store: CompanionStore,
        biometric: BiometricAuthService,
        pushManager: WakePushManager,
        updateChecker: AppUpdateChecker? = nil,
        onOpenPairing: @escaping () -> Void
    ) {
        self.store = store
        self.biometric = biometric
        self.pushManager = pushManager
        self.updateChecker = updateChecker
        self.onOpenPairing = onOpenPairing
    }

    public var body: some View {
        let _ = store.language
        NavigationStack {
            List {
                // 顶部一行极简连接状态交代
                Section {
                    HStack(spacing: 8) {
                        Circle()
                            .fill(overallStatusColor)
                            .frame(width: 8, height: 8)
                        Text(overallStatusText)
                            .font(.subheadline)
                            .foregroundStyle(CompanionTheme.inkPrimary)
                    }
                    .padding(.vertical, 2)
                }

                // 已配对 Hosts
                Section {
                    if store.hosts.isEmpty {
                        Button(L10n.t("hosts.pair_first"), action: onOpenPairing)
                    } else {
                        ForEach(store.hosts) { host in
                            hostRow(host)
                        }
                    }
                } header: {
                    Text(L10n.t("hosts.section_paired"))
                }

                // 离线待同步操作队列
                if !store.pendingOfflineActions.isEmpty {
                    Section {
                        ForEach(store.pendingOfflineActions) { action in
                            HStack {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(localizedActionName(action.payload.actionName))
                                        .font(.subheadline.weight(.medium))
                                    Text(action.lastError ?? L10n.t("hosts.waiting_connection"))
                                        .font(.caption)
                                        .foregroundStyle(
                                            action.status == .failed
                                                ? CompanionTheme.errorCrimson
                                                : CompanionTheme.inkSecondary
                                        )
                                }
                                Spacer()
                                Button(L10n.t("common.drop")) {
                                    Task {
                                        await store.discardOfflineAction(idempotencyKey: action.idempotencyKey)
                                    }
                                }
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(CompanionTheme.errorCrimson)
                            }
                        }

                        Button(L10n.t("hosts.retry_queued")) {
                            Task { await store.flushOfflineQueue() }
                        }
                    } header: {
                        Text(L10n.t("hosts.section_offline_queue"))
                    }
                }

                // 设备安全与原生能力
                Section {
                    Picker(selection: $store.language) {
                        ForEach(CompanionLanguage.allCases) { option in
                            Text(option.nativeDisplayName).tag(option)
                        }
                    } label: {
                        Label(L10n.t("language.title"), systemImage: "globe")
                    }

                    Toggle(isOn: $biometric.isLockEnabled) {
                        Label(
                            L10n.f("hosts.biometric_lock", biometric.biometryDisplayName),
                            systemImage: biometric.biometrySystemImage
                        )
                    }

                    HStack {
                        Label(L10n.t("hosts.wake_notifications"), systemImage: "bell.badge")
                        Spacer()
                        switch pushManager.authorizationStatus {
                        case .authorized, .provisional, .ephemeral:
                            Text(pushManager.apnsHexToken == nil ? L10n.t("common.enabled") : L10n.t("hosts.apns_ready"))
                                .font(.caption.weight(.medium))
                                .foregroundStyle(CompanionTheme.settledEmerald)
                        case .denied:
                            #if os(iOS)
                            Button {
                                if let settingsURL = URL(string: UIApplication.openSettingsURLString) {
                                    openURL(settingsURL)
                                }
                            } label: {
                                HStack(spacing: 4) {
                                    Text(L10n.t("hosts.open_settings"))
                                    Image(systemName: "arrow.up.right")
                                        .font(.system(size: 10, weight: .semibold))
                                }
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(CompanionTheme.errorCrimson)
                            }
                            .buttonStyle(.borderless)
                            #else
                            Text(L10n.t("hosts.denied_in_settings"))
                                .font(.caption)
                                .foregroundStyle(CompanionTheme.errorCrimson)
                            #endif
                        default:
                            Button(L10n.t("common.enable")) {
                                Task { await pushManager.requestPermissionAndRegister() }
                            }
                            .font(.caption.weight(.semibold))
                        }
                    }

                    HStack {
                        Label(
                            store.usesPerHostDeviceKeys ? L10n.t("hosts.device_keys") : L10n.t("hosts.device_key"),
                            systemImage: "key"
                        )
                        Spacer()
                        Text(
                            store.usesPerHostDeviceKeys
                                ? L10n.t("hosts.per_host_ed25519")
                                : store.loadDevicePublicKeyFingerprint()
                        )
                        .font(store.usesPerHostDeviceKeys ? .caption : .caption.monospaced())
                        .foregroundStyle(CompanionTheme.inkSecondary)
                    }
                } header: {
                    Text(L10n.t("hosts.section_security"))
                }

                // 应用版本与更新检查
                if let checker = updateChecker {
                    appUpdateSection(checker)
                }
            }
            .navigationTitle(L10n.t("hosts.title"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.t("common.done")) { dismiss() }
                }
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        dismiss()
                        onOpenPairing()
                    } label: {
                        Image(systemName: "plus")
                    }
                    .accessibilityLabel(L10n.t("hosts.pair_another_a11y"))
                }
            }
            .sheet(item: $hostEditingRelay) { host in
                RemoteRelayConfigSheet(host: host, store: store)
                    .environment(\.locale, store.resolvedLocale)
                    .presentationDetents([.medium, .large])
                    .presentationDragIndicator(.visible)
            }
            .alert(
                L10n.t("hosts.rename_title"),
                isPresented: Binding(
                    get: { hostRenaming != nil },
                    set: { if !$0 { hostRenaming = nil } }
                )
            ) {
                TextField(L10n.t("hosts.rename_placeholder"), text: $renameDraft)
                Button(L10n.t("common.cancel"), role: .cancel) {
                    hostRenaming = nil
                }
                Button(L10n.t("common.save")) {
                    if let target = hostRenaming {
                        let nextName = renameDraft
                        Task { await store.renameHost(target, displayName: nextName) }
                    }
                    hostRenaming = nil
                }
            }
            .confirmationDialog(
                L10n.f("hosts.disconnect_confirm_title", hostPendingRevoke?.displayName ?? L10n.t("relay.host_label")),
                isPresented: Binding(
                    get: { hostPendingRevoke != nil },
                    set: { if !$0 { hostPendingRevoke = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(L10n.t("hosts.disconnect_confirm_action"), role: .destructive) {
                    if let target = hostPendingRevoke {
                        Task { await store.revokeAndRemoveHost(target) }
                    }
                    hostPendingRevoke = nil
                }
                Button(L10n.t("common.cancel"), role: .cancel) {
                    hostPendingRevoke = nil
                }
            } message: {
                Text(L10n.t("hosts.disconnect_confirm_message"))
            }
        }
    }

    private var overallStatusColor: Color {
        if store.hosts.isEmpty { return CompanionTheme.inkTertiary }
        if !store.unhealthyHosts.isEmpty { return CompanionTheme.approvalAmber }
        return CompanionTheme.settledEmerald
    }

    private var overallStatusText: String {
        if store.hosts.isEmpty { return L10n.t("hosts.status_none") }
        let unhealthy = store.unhealthyHosts.count
        if unhealthy == 0 {
            if store.hosts.count == 1, let only = store.hosts.first {
                return only.transportMode == .relay
                    ? L10n.t("hosts.status_connected_relay")
                    : L10n.t("connection.connected")
            }
            return L10n.f("hosts.status_all_connected", store.hosts.count)
        }
        return L10n.f("hosts.status_some_unreachable", unhealthy, store.hosts.count)
    }

    private func hostRow(_ host: HostRecord) -> some View {
        let state = store.hostStates[host.hostId] ?? (host.isRevoked ? .revoked : .online)
        let scopesSummary = host.scopes.map(\.displayName).joined(separator: " · ")
        let statusPresentation = transportPresentation(for: host, state: state)
        let addressDisplay = primaryAddressDisplay(for: host)

        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Circle()
                    .fill(statusPresentation.dotColor)
                    .frame(width: 7, height: 7)
                Text(host.displayName)
                    .font(.body.weight(.medium))
                    .foregroundStyle(CompanionTheme.inkPrimary)
                if host.isDemo {
                    Text(L10n.t("common.preview"))
                        .font(.caption2.weight(.medium))
                        .foregroundStyle(CompanionTheme.inkTertiary)
                }
                Spacer()
                Text(statusPresentation.label)
                    .font(.caption)
                    .foregroundStyle(statusPresentation.textColor)
            }

            if !addressDisplay.isEmpty {
                Text(addressDisplay)
                    .font(.caption.monospaced())
                    .foregroundStyle(CompanionTheme.inkTertiary)
                    .lineLimit(1)
            }

            if let fingerprint = host.e2eeFingerprint, !fingerprint.isEmpty {
                HStack(spacing: 5) {
                    Image(systemName: "lock.shield")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(CompanionTheme.settledEmerald)
                    Text("E2EE · \(fingerprint)")
                        .font(.caption2.monospaced())
                        .foregroundStyle(CompanionTheme.inkSecondary)
                        .lineLimit(1)
                }
            }

            if !host.isDemo && !host.deviceId.isEmpty {
                Text(L10n.f("hosts.device_prefix", abbreviatedDeviceId(host.deviceId)))
                    .font(.caption2.monospaced())
                    .foregroundStyle(CompanionTheme.inkTertiary)
                    .lineLimit(1)
            }

            if case .offline(let reason) = state, !reason.isEmpty {
                Text(reason)
                    .font(.caption2)
                    .foregroundStyle(CompanionTheme.approvalAmber)
                    .lineLimit(2)
            }

            if !host.isDemo, !state.isHealthy, let lastSynced = host.lastSyncedAt {
                Text(lastSyncedDisplay(lastSynced))
                    .font(.caption2)
                    .foregroundStyle(CompanionTheme.inkTertiary)
                    .lineLimit(1)
            }

            HStack(spacing: 12) {
                Text(scopesSummary)
                    .font(.caption)
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .lineLimit(1)
                Spacer(minLength: 4)
                if case .offline = state, !host.isDemo {
                    Button {
                        CompanionHaptics.selection()
                        Task { await store.retryHost(host) }
                    } label: {
                        if store.retryingHostIds.contains(host.hostId) {
                            ProgressView().controlSize(.mini)
                        } else {
                            Text(L10n.t("hosts.retry_connect"))
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(CompanionTheme.inkPrimary)
                        }
                    }
                    .disabled(store.retryingHostIds.contains(host.hostId))
                    .buttonStyle(.borderless)
                }
                if state == .revoked || host.isRevoked {
                    Button(L10n.t("hosts.re_pair")) {
                        dismiss()
                        onOpenPairing()
                    }
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkPrimary)
                    .buttonStyle(.borderless)
                } else if !host.isDemo {
                    Button(L10n.t("hosts.rename")) {
                        renameDraft = host.displayName
                        hostRenaming = host
                    }
                    .font(.caption.weight(.medium))
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .buttonStyle(.borderless)

                    Button(L10n.t("hosts.remote_relay")) {
                        hostEditingRelay = host
                    }
                    .font(.caption.weight(.medium))
                    .foregroundStyle(CompanionTheme.inkPrimary)
                    .buttonStyle(.borderless)
                }
                Button(L10n.t("hosts.disconnect")) {
                    hostPendingRevoke = host
                }
                .font(.caption.weight(.medium))
                .foregroundStyle(CompanionTheme.errorCrimson)
                .buttonStyle(.borderless)
            }
            .padding(.top, 2)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .onTapGesture {
            if !host.isDemo {
                hostEditingRelay = host
            }
        }
    }

    private func transportPresentation(
        for host: HostRecord,
        state: HostConnectionState
    ) -> (label: String, dotColor: Color, textColor: Color) {
        switch state {
        case .revoked:
            return (L10n.t("connection.revoked"), CompanionTheme.errorCrimson, CompanionTheme.errorCrimson)
        case .offline:
            return (HostTransportMode.offline.displayLabel, CompanionTheme.inkTertiary, CompanionTheme.inkSecondary)
        case .syncing:
            return (L10n.t("connection.syncing"), CompanionTheme.approvalAmber, CompanionTheme.inkSecondary)
        case .online:
            switch host.transportMode {
            case .direct:
                return (HostTransportMode.direct.displayLabel, CompanionTheme.settledEmerald, CompanionTheme.settledEmerald)
            case .relay:
                return (HostTransportMode.relay.displayLabel, CompanionTheme.settledEmerald, CompanionTheme.settledEmerald)
            case .offline:
                return (HostTransportMode.offline.displayLabel, CompanionTheme.inkTertiary, CompanionTheme.inkSecondary)
            }
        }
    }

    private func primaryAddressDisplay(for host: HostRecord) -> String {
        let baseStr = host.baseURL.absoluteString
        let isPlaceholderBase = baseStr == "https://relay.invalid"
        if let relay = host.relayUrl, !relay.isEmpty {
            if isPlaceholderBase || relay == baseStr {
                return relay
            }
            return L10n.f("hosts.relay_configured_suffix", baseStr)
        }
        return isPlaceholderBase ? "" : baseStr
    }

    private func localizedActionName(_ raw: String) -> String {
        switch raw {
        case "approve": return L10n.t("action.approve")
        case "deny": return L10n.t("action.deny")
        case "reply", "select_option": return L10n.t("action.reply")
        case "mark_read": return L10n.t("action.mark_read")
        default: return raw.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    private func lastSyncedDisplay(_ date: Date) -> String {
        let seconds = max(0, Int(Date().timeIntervalSince(date)))
        if seconds < 45 {
            return L10n.t("hosts.last_synced_now")
        }
        return L10n.f("hosts.last_synced", CompactRelativeTime.string(from: date))
    }

    private func appUpdateSection(_ checker: AppUpdateChecker) -> some View {
        Section {
            HStack {
                Label(L10n.t("update.current_version"), systemImage: "info.circle")
                Spacer()
                Text("v\(checker.currentVersion.displayString)")
                    .font(.caption.monospaced())
                    .foregroundStyle(CompanionTheme.inkSecondary)
            }

            if let update = checker.availableUpdate {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text(L10n.f("update.available_title", update.displayVersion))
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(CompanionTheme.inkPrimary)
                        Spacer()
                        if let actionURL = checker.resolvedActionURL(for: update) {
                            Button(
                                actionURL.scheme == "itms-beta"
                                    ? L10n.t("update.open_testflight")
                                    : L10n.t("update.action_update")
                            ) {
                                CompanionHaptics.selection()
                                openURL(actionURL)
                            }
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(CompanionTheme.inkInverse)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(Capsule().fill(CompanionTheme.accentCharcoal))
                            .buttonStyle(.borderless)
                        }
                    }

                    if let notes = update.releaseNotes, !notes.isEmpty {
                        Text(notes)
                            .font(.caption)
                            .foregroundStyle(CompanionTheme.inkSecondary)
                            .lineLimit(3)
                    }
                }
                .padding(.vertical, 2)
            }

            Button {
                CompanionHaptics.selection()
                Task { await checker.checkNow() }
            } label: {
                HStack {
                    Text(
                        checker.isChecking
                            ? L10n.t("update.checking")
                            : L10n.t("update.check_now")
                    )
                    .foregroundStyle(CompanionTheme.inkPrimary)
                    Spacer()
                    if checker.isChecking {
                        ProgressView().controlSize(.small)
                    } else {
                        updateStatusTrailingLabel(checker)
                    }
                }
            }
            .disabled(checker.isChecking)
        } header: {
            Text(L10n.t("update.section_title"))
        }
    }

    @ViewBuilder
    private func updateStatusTrailingLabel(_ checker: AppUpdateChecker) -> some View {
        switch checker.status {
        case .upToDate:
            Text(L10n.t("update.up_to_date"))
                .font(.caption)
                .foregroundStyle(CompanionTheme.settledEmerald)
        case .failed:
            Text(L10n.t("update.check_failed"))
                .font(.caption)
                .foregroundStyle(CompanionTheme.errorCrimson)
        default:
            EmptyView()
        }
    }

    private func abbreviatedDeviceId(_ id: String) -> String {
        guard id.count > 16 else { return id }
        return "\(id.prefix(10))…\(id.suffix(6))"
    }
}

/// 轻量 Apple HIG 远端加密中转配置 Sheet（修改/清空 `relay_url` 与可选口令）。
private struct RemoteRelayConfigSheet: View {
    let host: HostRecord
    @Bindable var store: CompanionStore
    @Environment(\.dismiss) private var dismiss

    @State private var relayURLText: String
    @State private var relayTokenText: String = ""
    @State private var isSaving: Bool = false
    @State private var errorMessage: String?

    init(host: HostRecord, store: CompanionStore) {
        self.host = host
        self.store = store
        self._relayURLText = State(initialValue: host.relayUrl ?? "")
    }

    var body: some View {
        let _ = store.language
        NavigationStack {
            Form {
                Section {
                    HStack {
                        Text(L10n.t("relay.host_label"))
                            .foregroundStyle(CompanionTheme.inkSecondary)
                        Spacer()
                        Text(host.displayName)
                            .foregroundStyle(CompanionTheme.inkPrimary)
                    }
                    HStack {
                        Text(L10n.t("relay.status_label"))
                            .foregroundStyle(CompanionTheme.inkSecondary)
                        Spacer()
                        Text(host.transportMode.displayLabel)
                            .foregroundStyle(
                                host.transportMode == .offline
                                    ? CompanionTheme.inkSecondary
                                    : CompanionTheme.settledEmerald
                            )
                    }
                    if let fingerprint = host.e2eeFingerprint, !fingerprint.isEmpty {
                        HStack {
                            Text(L10n.t("relay.e2ee_fingerprint"))
                                .foregroundStyle(CompanionTheme.inkSecondary)
                            Spacer()
                            Text(fingerprint)
                                .font(.caption.monospaced())
                                .foregroundStyle(CompanionTheme.inkPrimary)
                        }
                    }
                }

                Section {
                    TextField(L10n.t("relay.url_placeholder"), text: $relayURLText)
                        .font(.subheadline.monospaced())
                        #if os(iOS)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        #endif
                        .autocorrectionDisabled()

                    SecureField(L10n.t("relay.token_placeholder"), text: $relayTokenText)
                        .font(.subheadline.monospaced())
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                        .autocorrectionDisabled()
                } header: {
                    Text(L10n.t("relay.title"))
                } footer: {
                    Text(L10n.t("relay.footer"))
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.caption)
                            .foregroundStyle(CompanionTheme.errorCrimson)
                    }
                }

                if host.relayUrl != nil {
                    Section {
                        Button(L10n.t("relay.clear_action"), role: .destructive) {
                            saveRelay(url: nil, token: nil)
                        }
                        .disabled(isSaving)
                    }
                }
            }
            .navigationTitle(L10n.t("relay.title"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.t("common.cancel")) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(isSaving ? L10n.t("common.saving") : L10n.t("common.save")) {
                        let trimmedURL = relayURLText.trimmingCharacters(in: .whitespacesAndNewlines)
                        let trimmedToken = relayTokenText.trimmingCharacters(in: .whitespacesAndNewlines)
                        saveRelay(
                            url: trimmedURL.isEmpty ? nil : trimmedURL,
                            token: trimmedToken.isEmpty ? nil : trimmedToken
                        )
                    }
                    .disabled(isSaving)
                }
            }
        }
    }

    private func saveRelay(url: String?, token: String?) {
        if let url,
           let parsed = URL(string: url),
           let scheme = parsed.scheme?.lowercased(),
           !(scheme == "https" || scheme == "http" || scheme == "wss" || scheme == "ws")
        {
            errorMessage = L10n.t("relay.invalid_scheme")
            return
        } else if let url, URL(string: url) == nil {
            errorMessage = L10n.t("relay.invalid_url")
            return
        }

        isSaving = true
        errorMessage = nil
        Task {
            defer { isSaving = false }
            do {
                try await store.updateHostRelay(
                    host: host,
                    relayUrl: url,
                    relayAuthToken: token
                )
                CompanionHaptics.success()
                dismiss()
            } catch {
                errorMessage = error.localizedDescription
                CompanionHaptics.warning()
            }
        }
    }
}
