import CCCCCompanionCore
import SwiftUI

/// Host 管理与安全设置页（纯正 Apple HIG 分组质感）：
/// - 顶部一行克制交代整体连接状态；
/// - 每个 Host 展示当前连接通道（`LAN Direct` / `Encrypted Relay` / `Offline` / `Revoked`）、只读 E2EE 指纹、
///   权限与设备标识，点击非演示 Host 可配置/清空远端中转与可选访问口令；
/// - 展示本机密钥说明、Face ID 锁开关、APNs wake-only 通知状态与离线待同步队列。
public struct HostsManagementView: View {
    @Bindable var store: CompanionStore
    @Bindable var biometric: BiometricAuthService
    @Bindable var pushManager: WakePushManager
    let onOpenPairing: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var hostPendingRevoke: HostRecord?
    @State private var hostEditingRelay: HostRecord?

    public init(
        store: CompanionStore,
        biometric: BiometricAuthService,
        pushManager: WakePushManager,
        onOpenPairing: @escaping () -> Void
    ) {
        self.store = store
        self.biometric = biometric
        self.pushManager = pushManager
        self.onOpenPairing = onOpenPairing
    }

    public var body: some View {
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
                        Button("Pair your first host", action: onOpenPairing)
                    } else {
                        ForEach(store.hosts) { host in
                            hostRow(host)
                        }
                    }
                } header: {
                    Text("Paired hosts")
                }

                // 离线待同步操作队列
                if !store.pendingOfflineActions.isEmpty {
                    Section {
                        ForEach(store.pendingOfflineActions) { action in
                            HStack {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(action.payload.actionName.replacingOccurrences(of: "_", with: " ").capitalized)
                                        .font(.subheadline.weight(.medium))
                                    Text(action.lastError ?? "Waiting for host connection")
                                        .font(.caption)
                                        .foregroundStyle(
                                            action.status == .failed
                                                ? CompanionTheme.errorCrimson
                                                : CompanionTheme.inkSecondary
                                        )
                                }
                                Spacer()
                                Button("Drop") {
                                    Task {
                                        await store.discardOfflineAction(idempotencyKey: action.idempotencyKey)
                                    }
                                }
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(CompanionTheme.errorCrimson)
                            }
                        }

                        Button("Retry queued actions") {
                            Task { await store.flushOfflineQueue() }
                        }
                    } header: {
                        Text("Offline queue")
                    }
                }

                // 设备安全与原生能力
                Section {
                    Toggle(isOn: $biometric.isLockEnabled) {
                        Label(
                            "\(biometric.biometryDisplayName) lock",
                            systemImage: biometric.biometrySystemImage
                        )
                    }

                    HStack {
                        Label("Wake-only notifications", systemImage: "bell.badge")
                        Spacer()
                        switch pushManager.authorizationStatus {
                        case .authorized, .provisional, .ephemeral:
                            Text(pushManager.apnsHexToken == nil ? "Enabled" : "APNs ready")
                                .font(.caption.weight(.medium))
                                .foregroundStyle(CompanionTheme.settledEmerald)
                        case .denied:
                            Text("Denied in Settings")
                                .font(.caption)
                                .foregroundStyle(CompanionTheme.errorCrimson)
                        default:
                            Button("Enable") {
                                Task { await pushManager.requestPermissionAndRegister() }
                            }
                            .font(.caption.weight(.semibold))
                        }
                    }

                    HStack {
                        Label(
                            store.usesPerHostDeviceKeys ? "Device keys" : "Device key",
                            systemImage: "key"
                        )
                        Spacer()
                        Text(
                            store.usesPerHostDeviceKeys
                                ? "Per-host Ed25519"
                                : store.loadDevicePublicKeyFingerprint()
                        )
                        .font(store.usesPerHostDeviceKeys ? .caption : .caption.monospaced())
                        .foregroundStyle(CompanionTheme.inkSecondary)
                    }
                } header: {
                    Text("Device & security")
                }
            }
            .navigationTitle("Hosts")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        dismiss()
                        onOpenPairing()
                    } label: {
                        Image(systemName: "plus")
                    }
                    .accessibilityLabel("Pair another host")
                }
            }
            .sheet(item: $hostEditingRelay) { host in
                RemoteRelayConfigSheet(host: host, store: store)
                    .presentationDetents([.medium, .large])
                    .presentationDragIndicator(.visible)
            }
            .confirmationDialog(
                "Disconnect \(hostPendingRevoke?.displayName ?? "host")?",
                isPresented: Binding(
                    get: { hostPendingRevoke != nil },
                    set: { if !$0 { hostPendingRevoke = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button("Revoke & disconnect", role: .destructive) {
                    if let target = hostPendingRevoke {
                        Task { await store.revokeAndRemoveHost(target) }
                    }
                    hostPendingRevoke = nil
                }
                Button("Cancel", role: .cancel) {
                    hostPendingRevoke = nil
                }
            } message: {
                Text("Revokes this device token on that host and clears its local queue. Other hosts remain unaffected.")
            }
        }
    }

    private var overallStatusColor: Color {
        if store.hosts.isEmpty { return CompanionTheme.inkTertiary }
        if !store.unhealthyHosts.isEmpty { return CompanionTheme.approvalAmber }
        return CompanionTheme.settledEmerald
    }

    private var overallStatusText: String {
        if store.hosts.isEmpty { return "No hosts paired" }
        let unhealthy = store.unhealthyHosts.count
        if unhealthy == 0 {
            if store.hosts.count == 1, let only = store.hosts.first {
                return only.transportMode == .relay ? "Connected via Encrypted Relay" : "Connected"
            }
            return "All \(store.hosts.count) hosts connected"
        }
        return "\(unhealthy) of \(store.hosts.count) hosts unreachable"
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
                    Text("Preview")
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
                Text("Device · \(abbreviatedDeviceId(host.deviceId))")
                    .font(.caption2.monospaced())
                    .foregroundStyle(CompanionTheme.inkTertiary)
                    .lineLimit(1)
            }

            HStack(spacing: 14) {
                Text(scopesSummary)
                    .font(.caption)
                    .foregroundStyle(CompanionTheme.inkSecondary)
                Spacer()
                if !host.isDemo {
                    Button("Remote Relay") {
                        hostEditingRelay = host
                    }
                    .font(.caption.weight(.medium))
                    .foregroundStyle(CompanionTheme.inkPrimary)
                    .buttonStyle(.borderless)
                }
                Button("Disconnect") {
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
            return ("Revoked", CompanionTheme.errorCrimson, CompanionTheme.errorCrimson)
        case .offline:
            return (HostTransportMode.offline.displayLabel, CompanionTheme.inkTertiary, CompanionTheme.inkSecondary)
        case .syncing:
            return ("Syncing", CompanionTheme.approvalAmber, CompanionTheme.inkSecondary)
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
            return "\(baseStr) · Relay configured"
        }
        return isPlaceholderBase ? "" : baseStr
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
        NavigationStack {
            Form {
                Section {
                    HStack {
                        Text("Host")
                            .foregroundStyle(CompanionTheme.inkSecondary)
                        Spacer()
                        Text(host.displayName)
                            .foregroundStyle(CompanionTheme.inkPrimary)
                    }
                    HStack {
                        Text("Status")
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
                            Text("E2EE Fingerprint")
                                .foregroundStyle(CompanionTheme.inkSecondary)
                            Spacer()
                            Text(fingerprint)
                                .font(.caption.monospaced())
                                .foregroundStyle(CompanionTheme.inkPrimary)
                        }
                    }
                }

                Section {
                    TextField("https://relay.example.com", text: $relayURLText)
                        .font(.subheadline.monospaced())
                        #if os(iOS)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        #endif
                        .autocorrectionDisabled()

                    SecureField("Relay access token (optional)", text: $relayTokenText)
                        .font(.subheadline.monospaced())
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                        .autocorrectionDisabled()
                } header: {
                    Text("Remote Relay")
                } footer: {
                    Text("Traffic through the relay is end-to-end encrypted. Leave the address empty to use LAN direct only.")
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
                        Button("Clear Remote Relay", role: .destructive) {
                            saveRelay(url: nil, token: nil)
                        }
                        .disabled(isSaving)
                    }
                }
            }
            .navigationTitle("Remote Relay")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(isSaving ? "Saving…" : "Save") {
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
            errorMessage = "Enter a valid https:// or wss:// relay address."
            return
        } else if let url, URL(string: url) == nil {
            errorMessage = "Enter a valid relay address."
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
