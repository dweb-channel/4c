import Foundation

/// 真实 LAN / Remote HTTP 伴侣适配器。
///
/// 兼容策略：
/// - 优先调用 Issue #22 规范的 `/api/v1/needs-you`、`/api/v1/companion/pairing/exchange`、
///   `/api/v1/companion/devices/{id}/revoke`、`/api/v1/companion/push/devices`；
/// - 若目标 Host 尚未升级到 #22（返回 404），平滑降级到现行 `/api/v1/reply-requests/summary`
///   与 `/api/v1/groups`、`/api/v1/groups/{id}/reply` 路由；
/// - 每次请求自动附加 Ed25519 请求签名与 `Authorization: Bearer` 凭据（凭据仅从 Keychain 静默读取）。
public final class LANHTTPClientAdapter: ClientCoreAdapter, @unchecked Sendable {
    private let session: URLSession
    private let identityStore: DeviceIdentityStore
    private let encoder: JSONEncoder
    private let decoder: JSONDecoder

    public init(
        session: URLSession = LANHTTPClientAdapter.makeDefaultSession(),
        identityStore: DeviceIdentityStore = DeviceIdentityStore()
    ) {
        self.session = session
        self.identityStore = identityStore
        self.encoder = JSONEncoder()
        self.decoder = JSONDecoder()
    }

    public static func makeDefaultSession() -> URLSession {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 12
        config.timeoutIntervalForResource = 25
        config.waitsForConnectivity = false
        return URLSession(configuration: config)
    }

    // MARK: - Needs You Aggregation

    public func fetchNeedsYou(host: HostRecord) async throws -> NeedsYouSummary {
        do {
            let (data, _) = try await performAuthenticatedRequest(
                host: host,
                method: "GET",
                pathAndQuery: "/api/v1/needs-you"
            )
            if let envelope = try? decoder.decode(APIResultEnvelope<NeedsYouSummary>.self, from: data),
               let summary = envelope.result
            {
                return summary
            }
            return try decoder.decode(NeedsYouSummary.self, from: data)
        } catch let error as ClientCoreError {
            if case .serverRejected(let code, _, _) = error, code == 404 {
                return try await fetchLegacyNeedsYouFallback(host: host)
            }
            throw error
        }
    }

    /// 兼容未升级到 #22 的现行 CCCC daemon（聚合成相同的 `NeedsYouSummary` 模型）。
    private func fetchLegacyNeedsYouFallback(host: HostRecord) async throws -> NeedsYouSummary {
        async let groupsDataTask = performAuthenticatedRequest(
            host: host,
            method: "GET",
            pathAndQuery: "/api/v1/groups"
        )
        async let pendingDataTask = performAuthenticatedRequest(
            host: host,
            method: "GET",
            pathAndQuery: "/api/v1/reply-requests/summary"
        )

        let (groupsData, _) = try await groupsDataTask
        let (pendingData, _) = try await pendingDataTask

        let groupsJSON = (try? decoder.decode(JSONValue.self, from: groupsData)) ?? .null
        let pendingJSON = (try? decoder.decode(JSONValue.self, from: pendingData)) ?? .null

        let rawGroups = groupsJSON["result"]?["groups"]?.arrayValue
            ?? groupsJSON["groups"]?.arrayValue
            ?? []
        let rawPending = pendingJSON["result"]?["items"]?.arrayValue
            ?? pendingJSON["result"]?["requests"]?.arrayValue
            ?? pendingJSON["items"]?.arrayValue
            ?? []

        var items: [NeedsYouItem] = []
        var countsByGroup: [String: Int] = [:]

        for entry in rawPending {
            guard let groupId = entry["group_id"]?.stringValue else { continue }
            let actorId = entry["by"]?.stringValue
                ?? entry["actor_id"]?.stringValue
                ?? "assistant"
            let summary = entry["prompt"]?.stringValue
                ?? entry["text"]?.stringValue
                ?? "Waiting for your reply"
            let since = entry["ts"]?.stringValue
                ?? entry["created_at"]?.stringValue
                ?? ISO8601DateParser.format()
            items.append(
                NeedsYouItem(
                    hostId: host.hostId,
                    groupId: groupId,
                    actorId: actorId,
                    kind: .waitingReply,
                    since: since,
                    summary: summary,
                    actionPayload: entry
                )
            )
            countsByGroup[groupId, default: 0] += 1
        }

        let groupCounts: [GroupNeedsYouCounts] = rawGroups.compactMap { entry in
            guard let groupId = entry["group_id"]?.stringValue else { return nil }
            let title = entry["title"]?.stringValue ?? groupId
            let state = entry["state"]?.stringValue ?? ""
            let running = state == "active" ? 1 : 0
            return GroupNeedsYouCounts(
                groupId: groupId,
                title: title,
                unreadCount: countsByGroup[groupId, default: 0],
                runningCount: running,
                needsYouCount: countsByGroup[groupId, default: 0]
            )
        }

        return NeedsYouSummary(
            hostId: host.hostId,
            generatedAt: ISO8601DateParser.format(),
            totalCount: items.count,
            items: items,
            groups: groupCounts
        )
    }

    // MARK: - Actions (Idempotent)

    public func executeAction(
        _ action: OfflineAction,
        host: HostRecord
    ) async throws -> IdempotentActionReceipt {
        guard host.hasScope(action.payload.requiredScope) else {
            throw ClientCoreError.insufficientScope(action.payload.requiredScope)
        }

        let (path, body) = buildActionRequest(action)
        let (data, _) = try await performAuthenticatedRequest(
            host: host,
            method: "POST",
            pathAndQuery: path,
            bodyData: try encoder.encode(body),
            extraHeaders: ["Idempotency-Key": action.idempotencyKey]
        )

        if let envelope = try? decoder.decode(APIResultEnvelope<IdempotentActionReceipt>.self, from: data),
           let receipt = envelope.result
        {
            return receipt
        }
        if let receipt = try? decoder.decode(IdempotentActionReceipt.self, from: data) {
            return receipt
        }
        let raw = (try? decoder.decode(JSONValue.self, from: data)) ?? .object([:])
        return IdempotentActionReceipt(
            idempotencyKey: action.idempotencyKey,
            action: action.payload.actionName,
            replayed: false,
            receipt: raw
        )
    }

    private func buildActionRequest(_ action: OfflineAction) -> (path: String, body: JSONValue) {
        let escapedGroup = action.groupId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? action.groupId

        switch action.payload {
        case .approve(let actorId, let approvalId, let generation, let interactionKind, let sourceEventId, let note):
            let escapedActor = actorId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? actorId
            let controlAction = (interactionKind == "interaction") ? "interaction" : "permission"
            var payload: [String: JSONValue] = [
                "action": .string(controlAction),
                "allow": .bool(true),
                "idempotency_key": .string(action.idempotencyKey),
            ]
            if let generation, !generation.isEmpty { payload["generation"] = .string(generation) }
            if let approvalId, !approvalId.isEmpty { payload["request_id"] = .string(approvalId) }
            if let sourceEventId, !sourceEventId.isEmpty { payload["source_event_id"] = .string(sourceEventId) }
            if let note, !note.isEmpty { payload["response"] = .string(note) }
            return ("/api/v1/groups/\(escapedGroup)/actors/\(escapedActor)/headless/control", .object(payload))

        case .deny(let actorId, let approvalId, let generation, let interactionKind, let sourceEventId, let reason):
            let escapedActor = actorId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? actorId
            let controlAction = (interactionKind == "interaction") ? "interaction" : "permission"
            var payload: [String: JSONValue] = [
                "action": .string(controlAction),
                "allow": .bool(false),
                "idempotency_key": .string(action.idempotencyKey),
            ]
            if let generation, !generation.isEmpty { payload["generation"] = .string(generation) }
            if let approvalId, !approvalId.isEmpty { payload["request_id"] = .string(approvalId) }
            if let sourceEventId, !sourceEventId.isEmpty { payload["source_event_id"] = .string(sourceEventId) }
            if let reason, !reason.isEmpty { payload["response"] = .string(reason) }
            return ("/api/v1/groups/\(escapedGroup)/actors/\(escapedActor)/headless/control", .object(payload))

        case .selectOption(let sourceEventId, let optionId, let note):
            let eventId = sourceEventId ?? action.targetItemId
            let escapedEvent = eventId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? eventId
            var answer: [String: JSONValue] = [
                "v": .integer(note == nil ? 1 : 2),
                "option_id": .string(optionId),
            ]
            if let note, !note.isEmpty { answer["note"] = .string(note) }
            let body: JSONValue = .object([
                "idempotency_key": .string(action.idempotencyKey),
                "answer": .object(answer),
            ])
            return ("/api/v1/groups/\(escapedGroup)/messages/\(escapedEvent)/reply-request/answer", body)

        case .reply(let sourceEventId, let actorId, let text):
            let cleanedActor = actorId.trimmingCharacters(in: .whitespacesAndNewlines)
            var payload: [String: JSONValue] = [
                "text": .string(text),
                "to": .array(cleanedActor.isEmpty ? [] : [.string(cleanedActor)]),
                "idempotency_key": .string(action.idempotencyKey),
            ]
            if let sourceEventId {
                payload["reply_to"] = .string(sourceEventId)
                return ("/api/v1/groups/\(escapedGroup)/reply", .object(payload))
            }
            return ("/api/v1/groups/\(escapedGroup)/send", .object(payload))

        case .markRead(_, let eventId):
            var payload: [String: JSONValue] = [
                "idempotency_key": .string(action.idempotencyKey),
            ]
            if let eventId, !eventId.isEmpty { payload["event_id"] = .string(eventId) }
            return ("/api/v1/groups/\(escapedGroup)/inbox/user/read", .object(payload))
        }
    }

    /// 供单元测试与契约校验复用精确 REST 请求构造。
    public static func buildActionRequestParts(_ action: OfflineAction) -> (path: String, body: JSONValue) {
        LANHTTPClientAdapter().buildActionRequest(action)
    }

    // MARK: - On-Demand Group Context (Lazy Load Only)

    public func fetchGroupContext(
        host: HostRecord,
        groupId: String,
        limit: Int
    ) async throws -> [ThreadMessage] {
        let escapedGroup = groupId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? groupId
        let path = "/api/v1/groups/\(escapedGroup)/ledger/tail?kind=chat&limit=\(max(1, min(limit, 30)))"
        let (data, _) = try await performAuthenticatedRequest(
            host: host,
            method: "GET",
            pathAndQuery: path
        )
        let root = (try? decoder.decode(JSONValue.self, from: data)) ?? .null
        let events = root["result"]?["events"]?.arrayValue
            ?? root["events"]?.arrayValue
            ?? []

        return events.compactMap { event -> ThreadMessage? in
            let kind = event["kind"]?.stringValue ?? ""
            guard kind.isEmpty || kind == "chat.message" else { return nil }
            let dataObj = event["data"] ?? event
            let text = dataObj["text"]?.stringValue?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            guard !text.isEmpty else { return nil }
            let id = event["id"]?.stringValue ?? UUID().uuidString
            let sender = event["by"]?.stringValue ?? dataObj["actor_id"]?.stringValue ?? "member"
            let ts = event["ts"]?.stringValue ?? ISO8601DateParser.format()
            return ThreadMessage(
                id: id,
                sender: sender,
                isUser: sender == "user",
                text: text,
                timestamp: ts
            )
        }
    }

    // MARK: - QR Pairing & Device Revocation

    public func exchangePairing(
        payload: DevicePairingPayload,
        endpoint: URL,
        deviceName: String,
        identity: DeviceSigningIdentity
    ) async throws -> PairingExchangeResponse {
        if payload.isExpired {
            throw ClientCoreError.pairingExpired
        }
        let signature = try identity.signPairing(
            pairingId: payload.pairingId,
            pairingCode: payload.pairingCode,
            hostId: payload.hostId
        )
        let requestModel = PairingExchangeRequest(
            pairingId: payload.pairingId,
            pairingCode: payload.pairingCode,
            deviceName: deviceName,
            publicKey: identity.publicKeyBase64,
            signature: signature,
            issueDeviceToken: false
        )

        let bodyData = try encoder.encode(requestModel)
        let url = buildURL(base: endpoint, pathAndQuery: "/api/v1/devices/pairing/exchange")
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.httpBody = bodyData
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("application/json", forHTTPHeaderField: "Accept")

        let (data, response) = try await executeRaw(request)
        try validateHTTPResponse(response, data: data)

        if let envelope = try? decoder.decode(APIResultEnvelope<PairingExchangeResponse>.self, from: data),
           let result = envelope.result
        {
            return result
        }
        return try decoder.decode(PairingExchangeResponse.self, from: data)
    }

    public func revokeDevice(host: HostRecord, deviceId: String) async throws {
        let escaped = deviceId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? deviceId
        _ = try await performAuthenticatedRequest(
            host: host,
            method: "DELETE",
            pathAndQuery: "/api/v1/devices/\(escaped)"
        )
    }

    public func cancelReplyRequest(host: HostRecord, groupId: String, sourceEventId: String) async throws {
        guard host.hasScope(.reply) else {
            throw ClientCoreError.insufficientScope(.reply)
        }
        let escapedGroup = groupId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? groupId
        let escapedEvent = sourceEventId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? sourceEventId
        _ = try await performAuthenticatedRequest(
            host: host,
            method: "POST",
            pathAndQuery: "/api/v1/groups/\(escapedGroup)/messages/\(escapedEvent)/reply-request/cancel",
            bodyData: Data("{}".utf8)
        )
    }

    // MARK: - Wake-Only Push Registration

    public func registerPushToken(
        host: HostRecord,
        request: PushDeviceRegisterRequest
    ) async throws -> PushDeviceView {
        let bodyData = try encoder.encode(request)
        let (data, _) = try await performAuthenticatedRequest(
            host: host,
            method: "POST",
            pathAndQuery: "/api/v1/push/devices",
            bodyData: bodyData
        )
        return try Self.decodePushDeviceView(from: data, decoder: decoder)
    }

    /// 兼容解析 #22 `{"ok": true, "result": {"push_device": ...}}`，并回退 `result` 与顶层结构。
    public static func decodePushDeviceView(
        from data: Data,
        decoder: JSONDecoder = JSONDecoder()
    ) throws -> PushDeviceView {
        if let wrapped = try? decoder.decode(APIResultEnvelope<PushDeviceResultWrapper>.self, from: data),
           let view = wrapped.result?.pushDevice
        {
            return view
        }
        if let envelope = try? decoder.decode(APIResultEnvelope<PushDeviceView>.self, from: data),
           let view = envelope.result
        {
            return view
        }
        return try decoder.decode(PushDeviceView.self, from: data)
    }

    // MARK: - Signed Request Transport (Pure Ed25519 + Optional Legacy Bearer + 401 Clock Skew Retry)

    private func performAuthenticatedRequest(
        host: HostRecord,
        method: String,
        pathAndQuery: String,
        bodyData: Data? = nil,
        extraHeaders: [String: String] = [:]
    ) async throws -> (Data, HTTPURLResponse) {
        let identity = try identityStore.loadOrCreateIdentity()
        let optionalToken = identityStore.loadDeviceToken(for: host.hostId)

        let first = try await sendSignedAttempt(
            host: host,
            method: method,
            pathAndQuery: pathAndQuery,
            bodyData: bodyData,
            extraHeaders: extraHeaders,
            identity: identity,
            bearerToken: optionalToken,
            timestamp: Int64(Date().timeIntervalSince1970)
        )

        if first.1.statusCode != 401 {
            try validateHTTPResponse(first.1, data: first.0)
            return first
        }

        // 401 时先向 `/api/v1/host/identity` 核对主机身份与时钟偏移，避免时钟漂移或错连主机误标 Revoked
        guard let serverIdentity = await fetchHostIdentity(baseURL: host.baseURL) else {
            throw ClientCoreError.hostUnreachable("Unable to verify host identity after 401.")
        }
        guard serverIdentity.hostId == host.hostId else {
            throw ClientCoreError.hostMismatch
        }

        let retry = try await sendSignedAttempt(
            host: host,
            method: method,
            pathAndQuery: pathAndQuery,
            bodyData: bodyData,
            extraHeaders: extraHeaders,
            identity: identity,
            bearerToken: optionalToken,
            timestamp: serverIdentity.serverTime
        )
        try validateHTTPResponse(retry.1, data: retry.0)
        return retry
    }

    private func sendSignedAttempt(
        host: HostRecord,
        method: String,
        pathAndQuery: String,
        bodyData: Data?,
        extraHeaders: [String: String],
        identity: DeviceSigningIdentity,
        bearerToken: String?,
        timestamp: Int64
    ) async throws -> (Data, HTTPURLResponse) {
        let signature = try identity.signRequest(
            method: method,
            pathAndQuery: pathAndQuery,
            timestamp: timestamp
        )

        let url = buildURL(base: host.baseURL, pathAndQuery: pathAndQuery)
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.httpBody = bodyData
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if bodyData != nil {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        if let bearerToken, !bearerToken.isEmpty {
            request.setValue("Bearer \(bearerToken)", forHTTPHeaderField: "Authorization")
        }
        request.setValue(host.deviceId, forHTTPHeaderField: "X-CCCC-Device-Id")
        request.setValue(String(timestamp), forHTTPHeaderField: "X-CCCC-Device-Timestamp")
        request.setValue(signature, forHTTPHeaderField: "X-CCCC-Device-Signature")
        for (header, value) in extraHeaders {
            request.setValue(value, forHTTPHeaderField: header)
        }

        return try await executeRaw(request)
    }

    private func fetchHostIdentity(baseURL: URL) async -> HostIdentityProbe? {
        let url = buildURL(base: baseURL, pathAndQuery: "/api/v1/host/identity")
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        guard let (data, response) = try? await executeRaw(request),
              response.statusCode == 200,
              let envelope = try? decoder.decode(APIResultEnvelope<HostIdentityProbe>.self, from: data),
              let result = envelope.result
        else {
            return nil
        }
        return result
    }

    private func executeRaw(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
        do {
            let (data, response) = try await session.data(for: request)
            guard let httpResponse = response as? HTTPURLResponse else {
                throw ClientCoreError.invalidResponse("Non-HTTP response")
            }
            return (data, httpResponse)
        } catch let error as ClientCoreError {
            throw error
        } catch {
            throw ClientCoreError.hostUnreachable(error.localizedDescription)
        }
    }

    private func validateHTTPResponse(_ response: HTTPURLResponse, data: Data) throws {
        switch response.statusCode {
        case 200..<300:
            return
        case 401:
            throw ClientCoreError.unauthorizedRevoked
        case 403:
            let payload = extractErrorPayload(from: data)
            let message = payload.message ?? "Permission denied"
            if message.localizedCaseInsensitiveContains("revoked") {
                throw ClientCoreError.unauthorizedRevoked
            }
            throw ClientCoreError.serverRejected(statusCode: 403, code: payload.code, message: message)
        default:
            let payload = extractErrorPayload(from: data)
            let message = payload.message ?? "HTTP \(response.statusCode)"
            throw ClientCoreError.serverRejected(statusCode: response.statusCode, code: payload.code, message: message)
        }
    }

    private func extractErrorPayload(from data: Data) -> (code: String?, message: String?) {
        guard let root = try? decoder.decode(JSONValue.self, from: data) else { return (nil, nil) }
        let code = root["error"]?["code"]?.stringValue ?? root["code"]?.stringValue
        let message = root["error"]?["message"]?.stringValue
            ?? root["error"]?.stringValue
            ?? root["message"]?.stringValue
        return (code, message)
    }

    private func buildURL(base: URL, pathAndQuery: String) -> URL {
        let baseString = base.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let normalizedPath = pathAndQuery.hasPrefix("/") ? pathAndQuery : "/\(pathAndQuery)"
        return URL(string: baseString + normalizedPath) ?? base
    }
}

private struct APIResultEnvelope<T: Decodable>: Decodable {
    let ok: Bool?
    let result: T?
}

private struct PushDeviceResultWrapper: Decodable {
    let pushDevice: PushDeviceView

    enum CodingKeys: String, CodingKey {
        case pushDevice = "push_device"
    }
}

private struct HostIdentityProbe: Decodable {
    let hostId: String
    let serverTime: Int64

    enum CodingKeys: String, CodingKey {
        case hostId = "host_id"
        case serverTime = "server_time"
    }
}
