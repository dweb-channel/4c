import Foundation

#if canImport(CcccClientCoreBindings)
import CcccClientCoreBindings

// MARK: - Live UniFFI Backend (Active When CcccClientCoreFFI.xcframework Is Present)

/// 将 `KeychainSecretStore` 桥接为 UniFFI `SecureStore` 回调，
/// 严格区分「不存在（返回 nil）」与「锁屏/Keychain 错误（抛出 SecureStoreError.Failed）」。
private final class KeychainUniFFISecureStore: CcccClientCoreBindings.SecureStore, @unchecked Sendable {
    private let secretStore: any SecretStore

    init(secretStore: any SecretStore) {
        self.secretStore = secretStore
    }

    func load(name: String) throws -> Data? {
        do {
            return try secretStore.readSecretThrowing(account: name)
        } catch {
            throw CcccClientCoreBindings.SecureStoreError.Failed(detail: error.localizedDescription)
        }
    }

    func save(name: String, secret: Data) throws {
        do {
            try secretStore.writeSecret(secret, account: name)
        } catch {
            throw CcccClientCoreBindings.SecureStoreError.Failed(detail: error.localizedDescription)
        }
    }

    func delete(name: String) throws {
        do {
            try secretStore.deleteSecretThrowing(account: name)
        } catch {
            throw CcccClientCoreBindings.SecureStoreError.Failed(detail: error.localizedDescription)
        }
    }
}

/// 真实 `CcccClientCoreBindings.ClientCore` 驱动实现。
public final class LiveRustCoreBackend: RustCoreBackend, @unchecked Sendable {
    private let core: CcccClientCoreBindings.ClientCore

    public init(databasePath: String, secretStore: any SecretStore = KeychainSecretStore()) throws {
        let storeBridge = KeychainUniFFISecureStore(secretStore: secretStore)
        do {
            self.core = try CcccClientCoreBindings.ClientCore.open(
                databasePath: databasePath,
                secrets: storeBridge
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func hosts() throws -> [RustHostSnapshot] {
        do {
            return try core.hosts().map(Self.mapHostView)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func inbox() throws -> RustInboxSnapshot {
        do {
            return Self.mapInbox(try core.inbox())
        } catch {
            throw Self.mapError(error)
        }
    }

    public func refresh() async throws -> RustInboxSnapshot {
        do {
            return Self.mapInbox(try await core.refresh())
        } catch {
            throw Self.mapError(error)
        }
    }

    public func refreshHost(hostId: String) async throws {
        do {
            try await core.refreshHost(hostId: hostId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func pair(
        baseUrl: String?,
        qrPayload: String,
        deviceName: String,
        label: String
    ) async throws -> RustHostSnapshot {
        do {
            let view = try await core.pair(
                baseUrl: baseUrl,
                qrPayload: qrPayload,
                deviceName: deviceName,
                label: label
            )
            return Self.mapHostView(view)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func pairWithRelayToken(
        baseUrl: String?,
        qrPayload: String,
        deviceName: String,
        label: String,
        relayAuthToken: String?
    ) async throws -> RustHostSnapshot {
        do {
            let view = try await core.pairWithRelayToken(
                baseUrl: baseUrl,
                qrPayload: qrPayload,
                deviceName: deviceName,
                label: label,
                relayAuthToken: relayAuthToken
            )
            return Self.mapHostView(view)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func setHostRelay(
        hostId: String,
        relayUrl: String?,
        relayAuthToken: String?
    ) async throws {
        do {
            try await core.setHostRelay(
                hostId: hostId,
                relayUrl: relayUrl,
                relayAuthToken: relayAuthToken
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func submit(
        hostId: String,
        command: RustActionCommand,
        idempotencyKey: String?
    ) async throws -> RustActionSubmission {
        let request: CcccClientCoreBindings.ActionRequest
        switch command {
        case .decide(let groupId, let actorId, let generation, let requestId, let allow):
            request = .decide(
                groupId: groupId,
                actorId: actorId,
                generation: generation,
                requestId: requestId,
                allow: allow
            )
        case .answer(let groupId, let sourceEventId, let optionId, let text):
            request = .answer(
                groupId: groupId,
                sourceEventId: sourceEventId,
                optionId: optionId,
                text: text
            )
        case .reply(let groupId, let eventId, let text):
            request = .reply(groupId: groupId, eventId: eventId, text: text)
        case .send(let groupId, let to, let text):
            request = .send(groupId: groupId, to: to, text: text)
        }

        do {
            let view = try await core.submit(
                hostId: hostId,
                request: request,
                idempotencyKey: idempotencyKey
            )
            let mappedState: RustActionDeliveryState
            switch view.state {
            case .pending: mappedState = .pending
            case .done: mappedState = .done
            case .failed: mappedState = .failed
            }
            return RustActionSubmission(
                actionId: view.actionId,
                state: mappedState,
                errorCode: view.errorCode,
                errorDetail: view.errorDetail
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    private static func threadMessage(_ message: CcccClientCoreBindings.Message) -> ThreadMessage {
        ThreadMessage(id: message.eventId, sender: message.by, isUser: message.by == "user",
                      text: message.text, timestamp: message.ts)
    }

    public func cachedMessages(hostId: String, groupId: String, limit: UInt32) throws -> [ThreadMessage] {
        try core.messages(hostId: hostId, groupId: groupId, limit: limit).map(Self.threadMessage)
    }

    public func syncMessages(hostId: String, groupId: String, limit: UInt32) async throws -> [ThreadMessage] {
        do {
            let messages = try await core.syncMessages(hostId: hostId, groupId: groupId, limit: limit)
            return messages.map(Self.threadMessage)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func markRead(hostId: String, groupId: String, eventId: String) async throws {
        do {
            try await core.markRead(hostId: hostId, groupId: groupId, eventId: eventId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func cancelReplyRequest(hostId: String, groupId: String, sourceEventId: String) async throws {
        do {
            try await core.cancelReplyRequest(
                hostId: hostId,
                groupId: groupId,
                sourceEventId: sourceEventId
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func removeHost(hostId: String) async throws {
        do {
            try await core.removeHost(hostId: hostId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func registerPush(
        hostId: String,
        platform: PushPlatform,
        pushToken: String,
        sandbox: Bool
    ) async throws {
        let rustPlatform: CcccClientCoreBindings.PushPlatform
        switch platform {
        case .apns: rustPlatform = .apns
        case .fcm: rustPlatform = .fcm
        case .webPush: rustPlatform = .webPush
        }
        do {
            try await core.registerPush(
                hostId: hostId,
                platform: rustPlatform,
                pushToken: pushToken,
                sandbox: sandbox
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func pendingActions(hostId: String) throws -> [OfflineAction] {
        do {
            return try core.actions(hostId: hostId)
                .filter { $0.state != .done }
                .map(Self.mapActionView)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func discardAction(hostId: String, actionId: String) throws -> Bool {
        do {
            return try core.discardAction(hostId: hostId, actionId: actionId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func startListening(onEvent: @escaping @Sendable (CompanionLiveChange) -> Void) -> Task<Void, Never>? {
        let listener = core.listen()
        return Task.detached(priority: .utility) {
            while !Task.isCancelled {
                guard let change = await listener.next() else { break }
                if Task.isCancelled { break }
                switch change {
                case let .messagesChanged(hostId, groupId):
                    onEvent(.messages(hostId: hostId, groupId: groupId))
                case .resync:
                    onEvent(.resync)
                default:
                    onEvent(.inbox)
                }
            }
        }
    }

    public func start() async throws {
        do {
            try await core.start()
        } catch {
            throw Self.mapError(error)
        }
    }

    public func stop() {
        core.stop()
    }

    // MARK: - UniFFI Mapping Helpers

    private static func mapActionView(_ view: CcccClientCoreBindings.ActionView) -> OfflineAction {
        let groupId: String
        let payload: OfflineActionPayload
        switch view.request {
        case .decide(let gId, let actorId, let generation, let requestId, let allow):
            groupId = gId
            payload = allow
                ? .approve(
                    actorId: actorId,
                    approvalId: requestId,
                    generation: generation,
                    interactionKind: "permission",
                    sourceEventId: nil,
                    note: nil
                )
                : .deny(
                    actorId: actorId,
                    approvalId: requestId,
                    generation: generation,
                    interactionKind: "permission",
                    sourceEventId: nil,
                    reason: nil
                )
        case .answer(let gId, let sourceEventId, let optionId, let text):
            groupId = gId
            payload = .selectOption(
                sourceEventId: sourceEventId,
                optionId: optionId ?? "",
                note: text
            )
        case .reply(let gId, let eventId, let text):
            groupId = gId
            payload = .reply(sourceEventId: eventId, actorId: "assistant", text: text)
        case .send(let gId, let to, let text):
            groupId = gId
            payload = .reply(sourceEventId: nil, actorId: to.first ?? "assistant", text: text)
        }

        let status: OfflineActionStatus = (view.state == .failed) ? .failed : .pending
        let createdAt = ISO8601DateParser.parse(view.createdAt) ?? Date()
        return OfflineAction(
            idempotencyKey: view.actionId,
            hostId: view.hostId,
            groupId: groupId,
            targetItemId: "\(view.hostId)::\(groupId)::\(view.actionId)",
            payload: payload,
            createdAt: createdAt,
            attemptCount: 1,
            status: status,
            lastError: view.errorDetail ?? view.errorCode
        )
    }

    private static func mapHostView(_ view: CcccClientCoreBindings.HostView) -> RustHostSnapshot {
        let status: RustHostSnapshot.Status
        switch view.status {
        case .online: status = .online
        case .offline: status = .offline
        case .revoked: status = .revoked
        }
        let scopes: [DeviceScope] = view.scopes.map { scope in
            switch scope {
            case .read: return .read
            case .reply: return .reply
            case .approve: return .approve
            }
        }
        let transportMode: HostTransportMode
        switch view.transportMode {
        case .direct: transportMode = .direct
        case .relay: transportMode = .relay
        case .offline: transportMode = .offline
        }
        return RustHostSnapshot(
            hostId: view.hostId,
            baseUrl: view.baseUrl,
            label: view.label,
            deviceId: view.deviceId,
            scopes: scopes,
            status: status,
            transportMode: transportMode,
            relayUrl: view.relayUrl,
            e2eeFingerprint: view.e2eeFingerprint,
            syncedAt: view.syncedAt
        )
    }

    private static func mapInbox(_ inbox: CcccClientCoreBindings.Inbox) -> RustInboxSnapshot {
        let hosts = inbox.hosts.map(mapHostView)
        let entries = inbox.entries.map { entry -> RustInboxEntrySnapshot in
            let kind: NeedsYouKind
            switch entry.kind {
            case .waitingApproval: kind = .waitingApproval
            case .waitingReply: kind = .waitingReply
            case .memberError: kind = .memberError
            case .doneUnread: kind = .doneUnread
            }
            return RustInboxEntrySnapshot(
                key: entry.key,
                hostId: entry.hostId,
                groupId: entry.groupId,
                actorId: entry.actorId,
                kind: kind,
                since: entry.since,
                summary: entry.summary,
                eventId: entry.eventId,
                approvalGeneration: entry.approval?.generation,
                approvalRequestId: entry.approval?.requestId,
                questionJSON: entry.questionJson,
                isDone: entry.actionState == .done
            )
        }
        let groups = inbox.groups.map { group in
            RustGroupSnapshot(
                hostId: group.hostId,
                groupId: group.groupId,
                title: group.title,
                unreadCount: Int(group.unreadCount),
                runningCount: Int(group.runningCount),
                needsYouCount: Int(group.needsYouCount)
            )
        }
        return RustInboxSnapshot(hosts: hosts, entries: entries, groups: groups)
    }

    private static func mapError(_ error: any Error) -> ClientCoreError {
        guard let rustError = error as? CcccClientCoreBindings.ClientError else {
            return .hostUnreachable(error.localizedDescription)
        }
        switch rustError {
        case .InvalidInput(let detail):
            return detail.localizedCaseInsensitiveContains("expired")
                ? .pairingExpired
                : .invalidPairingPayload(detail)
        case .NotPaired:
            return .missingHostCredential("Host is not paired.")
        case .Revoked:
            return .unauthorizedRevoked
        case .Unavailable(let detail):
            return .hostUnreachable(detail)
        case .Busy(let code, let detail):
            return .serverRejected(statusCode: 503, code: code, message: detail)
        case .Rejected(let status, let code, let detail):
            return .serverRejected(statusCode: Int(status), code: code, message: detail)
        case .Conflict(let detail):
            return .conflict(detail)
        case .HostMismatch:
            return .hostMismatch
        case .SecureStorage(let detail):
            return .secureStorage(detail)
        case .Storage(let detail):
            return .invalidResponse(detail)
        }
    }
}
#endif
