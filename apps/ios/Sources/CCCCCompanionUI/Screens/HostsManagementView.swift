import CCCCCompanionCore
import SwiftUI

/// Host 管理与安全设置页：
/// - 展示全部已配对 Host、连接状态、授予的权限 Scope 与单 Host 撤销/断开；
/// - 展示本机 Ed25519 公钥指纹、Face ID 锁开关、APNs wake-only 通知状态与离线待同步队列。
public struct HostsManagementView: View {
    @Bindable var store: CompanionStore
    @Bindable var biometric: BiometricAuthService
    @Bindable var pushManager: WakePushManager
    let onOpenPairing: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var hostPendingRevoke: HostRecord?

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
            return store.hosts.count == 1
                ? "Connected"
                : "All \(store.hosts.count) hosts connected"
        }
        return "\(unhealthy) of \(store.hosts.count) hosts unreachable"
    }

    private func hostRow(_ host: HostRecord) -> some View {
        let state = store.hostStates[host.hostId] ?? (host.isRevoked ? .revoked : .online)
        let scopesSummary = host.scopes.map(\.displayName).joined(separator: " · ")
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                HostStatusDot(state: state)
                Text(host.displayName)
                    .font(.body.weight(.medium))
                    .foregroundStyle(CompanionTheme.inkPrimary)
                if host.isDemo {
                    Text("Preview")
                        .font(.caption2.weight(.medium))
                        .foregroundStyle(CompanionTheme.inkTertiary)
                }
                Spacer()
                Text(state.label)
                    .font(.caption)
                    .foregroundStyle(state.isHealthy ? CompanionTheme.settledEmerald : CompanionTheme.errorCrimson)
            }

            Text(host.baseURL.absoluteString)
                .font(.caption.monospaced())
                .foregroundStyle(CompanionTheme.inkTertiary)
                .lineLimit(1)

            if !host.isDemo && !host.deviceId.isEmpty {
                Text("Device · \(abbreviatedDeviceId(host.deviceId))")
                    .font(.caption2.monospaced())
                    .foregroundStyle(CompanionTheme.inkTertiary)
                    .lineLimit(1)
            }

            HStack {
                Text(scopesSummary)
                    .font(.caption)
                    .foregroundStyle(CompanionTheme.inkSecondary)
                Spacer()
                Button("Disconnect") {
                    hostPendingRevoke = host
                }
                .font(.caption.weight(.medium))
                .foregroundStyle(CompanionTheme.errorCrimson)
                .buttonStyle(.borderless)
            }
        }
        .padding(.vertical, 4)
    }

    private func abbreviatedDeviceId(_ id: String) -> String {
        guard id.count > 16 else { return id }
        return "\(id.prefix(10))…\(id.suffix(6))"
    }
}
