import Foundation

/// 组合适配器：
/// - 真实 Host 优先走 `#23 RustClientCoreAdapter`（当已打包 `CcccClientCoreFFI.xcframework` 时自动启用），
///   未预编 `.xcframework` 的干净检出环境无缝回退至 `LANHTTPClientAdapter`；
/// - 演示 Host 由 `PreviewClientAdapter` 驱动；
/// - 提供多 Host 并发刷新与单点故障完全隔离。
public final class CompositeClientAdapter: ClientCoreAdapter, Sendable {
    private let liveAdapter: any ClientCoreAdapter
    private let previewAdapter: any ClientCoreAdapter

    public init(
        liveAdapter: (any ClientCoreAdapter)? = nil,
        previewAdapter: any ClientCoreAdapter = PreviewClientAdapter()
    ) {
        self.liveAdapter = liveAdapter ?? Self.makeDefaultLiveAdapter()
        self.previewAdapter = previewAdapter
    }

    public static func makeDefaultLiveAdapter(
        secretStore: any SecretStore = KeychainSecretStore()
    ) -> any ClientCoreAdapter {
        if let rustAdapter = RustClientCoreAdapter.makeDefaultIfAvailable(secretStore: secretStore) {
            return rustAdapter
        }
        return LANHTTPClientAdapter(identityStore: DeviceIdentityStore(secretStore: secretStore))
    }

    private func adapter(for host: HostRecord) -> any ClientCoreAdapter {
        host.isDemo ? previewAdapter : liveAdapter
    }

    public func fetchNeedsYou(host: HostRecord) async throws -> NeedsYouSummary {
        try await adapter(for: host).fetchNeedsYou(host: host)
    }

    public func executeAction(
        _ action: OfflineAction,
        host: HostRecord
    ) async throws -> IdempotentActionReceipt {
        try await adapter(for: host).executeAction(action, host: host)
    }

    public func fetchGroupContext(
        host: HostRecord,
        groupId: String,
        limit: Int
    ) async throws -> [ThreadMessage] {
        try await adapter(for: host).fetchGroupContext(host: host, groupId: groupId, limit: limit)
    }

    public func exchangePairing(
        payload: DevicePairingPayload,
        endpoint: URL,
        deviceName: String,
        identity: DeviceSigningIdentity
    ) async throws -> PairingExchangeResponse {
        try await liveAdapter.exchangePairing(
            payload: payload,
            endpoint: endpoint,
            deviceName: deviceName,
            identity: identity
        )
    }

    public func pairWithQR(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        identityStore: DeviceIdentityStore
    ) async throws -> HostRecord {
        try await liveAdapter.pairWithQR(
            payload: payload,
            endpoint: endpoint,
            hostDisplayName: hostDisplayName,
            deviceName: deviceName,
            identityStore: identityStore
        )
    }

    public func markRead(host: HostRecord, groupId: String, eventId: String) async throws {
        try await adapter(for: host).markRead(host: host, groupId: groupId, eventId: eventId)
    }

    public func revokeDevice(host: HostRecord, deviceId: String) async throws {
        try await adapter(for: host).revokeDevice(host: host, deviceId: deviceId)
    }

    public func registerPushToken(
        host: HostRecord,
        request: PushDeviceRegisterRequest
    ) async throws -> PushDeviceView {
        try await adapter(for: host).registerPushToken(host: host, request: request)
    }

    public func loadManagedHosts() async -> [HostRecord]? {
        await liveAdapter.loadManagedHosts()
    }

    public func startLiveSync() async {
        await liveAdapter.startLiveSync()
    }

    public func stopLiveSync() async {
        await liveAdapter.stopLiveSync()
    }

    /// 并发刷新全部已配对 Host；若底层为 Rust 核心则复用其原生跨 Host 刷新 + 401 校时，
    /// 任意单个 Host 超时、离线或撤销只记录其自身状态，绝不拖垮其他 Host。
    public func refreshAllHosts(_ hosts: [HostRecord]) async -> [HostRefreshOutcome] {
        let liveHosts = hosts.filter { !$0.isDemo }
        let demoHosts = hosts.filter(\.isDemo)

        var outcomes: [HostRefreshOutcome] = []

        if !liveHosts.isEmpty {
            if let managed = await liveAdapter.refreshManagedHosts(liveHosts) {
                outcomes.append(contentsOf: managed)
            } else {
                outcomes.append(contentsOf: await refreshIndividually(liveHosts))
            }
        }

        if !demoHosts.isEmpty {
            outcomes.append(contentsOf: await refreshIndividually(demoHosts))
        }

        return outcomes
    }

    private func refreshIndividually(_ hosts: [HostRecord]) async -> [HostRefreshOutcome] {
        await withTaskGroup(of: HostRefreshOutcome.self) { group in
            for host in hosts {
                group.addTask { [self] in
                    if host.isRevoked {
                        return HostRefreshOutcome(
                            hostId: host.hostId,
                            summary: nil,
                            connectionState: .revoked,
                            error: .unauthorizedRevoked
                        )
                    }
                    do {
                        let summary = try await self.fetchNeedsYou(host: host)
                        return HostRefreshOutcome(
                            hostId: host.hostId,
                            summary: summary,
                            connectionState: .online
                        )
                    } catch let error as ClientCoreError {
                        let state: HostConnectionState = (error == .unauthorizedRevoked)
                            ? .revoked
                            : .offline(reason: error.localizedDescription)
                        return HostRefreshOutcome(
                            hostId: host.hostId,
                            summary: nil,
                            connectionState: state,
                            error: error
                        )
                    } catch {
                        return HostRefreshOutcome(
                            hostId: host.hostId,
                            summary: nil,
                            connectionState: .offline(reason: error.localizedDescription),
                            error: .hostUnreachable(error.localizedDescription)
                        )
                    }
                }
            }

            var outcomes: [HostRefreshOutcome] = []
            for await outcome in group {
                outcomes.append(outcome)
            }
            return outcomes
        }
    }
}
