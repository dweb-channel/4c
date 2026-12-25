import Foundation

/// 组合适配器：自动路由真实配对 Host（LAN HTTP）与演示 Host（Preview），
/// 并提供多 Host 并发刷新与单点故障完全隔离能力。
public final class CompositeClientAdapter: ClientCoreAdapter, Sendable {
    private let liveAdapter: any ClientCoreAdapter
    private let previewAdapter: any ClientCoreAdapter

    public init(
        liveAdapter: any ClientCoreAdapter = LANHTTPClientAdapter(),
        previewAdapter: any ClientCoreAdapter = PreviewClientAdapter()
    ) {
        self.liveAdapter = liveAdapter
        self.previewAdapter = previewAdapter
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

    public func revokeDevice(host: HostRecord, deviceId: String) async throws {
        try await adapter(for: host).revokeDevice(host: host, deviceId: deviceId)
    }

    public func registerPushToken(
        host: HostRecord,
        request: PushDeviceRegisterRequest
    ) async throws -> PushDeviceView {
        try await adapter(for: host).registerPushToken(host: host, request: request)
    }

    /// 并发刷新全部已配对 Host；任意单个 Host 超时、离线或撤销只记录其自身状态，绝不拖垮其他 Host。
    public func refreshAllHosts(_ hosts: [HostRecord]) async -> [HostRefreshOutcome] {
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
