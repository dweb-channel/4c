import Foundation

/// 伴侣设备最小权限范围，严格对齐 #22 `DeviceScope`。
public enum DeviceScope: String, Codable, Sendable, Hashable, CaseIterable, Identifiable {
    case read
    case reply
    case approve

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .read: return L10n.t("scope.read")
        case .reply: return L10n.t("scope.reply")
        case .approve: return L10n.t("scope.approve")
        }
    }
}

/// 从配对二维码解析出的载荷（对齐 #22 / Phase 2A 标准 JSON `qr_payload` 并兼容 `cccc://pair` URL）。
public struct DevicePairingPayload: Codable, Sendable, Equatable {
    public let version: Int
    public let hostId: String
    public let hostPublicKey: String
    public let pairingId: String
    public let pairingCode: String
    public let expiresAt: String
    public let baseURL: URL?
    public let relayURL: URL?
    public let hostE2eePublicKey: String?
    public let hostLabel: String?
    public let scopes: [DeviceScope]?

    public enum CodingKeys: String, CodingKey {
        case version = "v"
        case hostId = "host_id"
        case hostPublicKey = "host_public_key"
        case pairingId = "pairing_id"
        case pairingCode = "pairing_code"
        case expiresAt = "expires_at"
        case baseURL = "base_url"
        case relayURL = "relay_url"
        case hostE2eePublicKey = "host_e2ee_public_key"
        case hostLabel = "label"
        case scopes
    }

    public init(
        version: Int = 1,
        hostId: String,
        hostPublicKey: String,
        pairingId: String,
        pairingCode: String,
        expiresAt: String,
        baseURL: URL? = nil,
        relayURL: URL? = nil,
        hostE2eePublicKey: String? = nil,
        hostLabel: String? = nil,
        scopes: [DeviceScope]? = nil
    ) {
        self.version = version
        self.hostId = hostId
        self.hostPublicKey = hostPublicKey
        self.pairingId = pairingId
        self.pairingCode = pairingCode
        self.expiresAt = expiresAt
        self.baseURL = baseURL
        self.relayURL = relayURL
        self.hostE2eePublicKey = hostE2eePublicKey
        self.hostLabel = hostLabel
        self.scopes = scopes
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.version = try container.decode(Int.self, forKey: .version)
        self.hostId = try container.decode(String.self, forKey: .hostId)
        self.hostPublicKey = try container.decodeIfPresent(String.self, forKey: .hostPublicKey) ?? ""
        self.pairingId = try container.decode(String.self, forKey: .pairingId)
        self.pairingCode = try container.decode(String.self, forKey: .pairingCode)
        self.expiresAt = try container.decode(String.self, forKey: .expiresAt)
        self.baseURL = try container.decodeIfPresent(URL.self, forKey: .baseURL)
        self.relayURL = try container.decodeIfPresent(URL.self, forKey: .relayURL)
        self.hostE2eePublicKey = try container.decodeIfPresent(String.self, forKey: .hostE2eePublicKey)
        self.hostLabel = try container.decodeIfPresent(String.self, forKey: .hostLabel)
        self.scopes = try container.decodeIfPresent([DeviceScope].self, forKey: .scopes)
    }

    public var isExpired: Bool {
        guard let date = ISO8601DateParser.parse(expiresAt) else { return false }
        return date < Date()
    }

    /// 序列化为标准 #22 配对 JSON 字符串（供 `cccc-client-core` `pair(baseUrl:qrPayload:...)` 直接消费）。
    public func canonicalQRPayloadJSON() -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        if let data = try? encoder.encode(self),
           let json = String(data: data, encoding: .utf8)
        {
            return json
        }
        return "{}"
    }
}

/// 配对兑换请求体，严格对齐 #22/#23 `PairingExchangeRequest`（支持 `issue_device_token: false` 纯 Ed25519 模式）。
public struct PairingExchangeRequest: Codable, Sendable, Equatable {
    public let pairingId: String
    public let pairingCode: String
    public let deviceName: String
    public let publicKey: String
    public let signature: String
    public let issueDeviceToken: Bool?

    public enum CodingKeys: String, CodingKey {
        case pairingId = "pairing_id"
        case pairingCode = "pairing_code"
        case deviceName = "device_name"
        case publicKey = "public_key"
        case signature
        case issueDeviceToken = "issue_device_token"
    }

    public init(
        pairingId: String,
        pairingCode: String,
        deviceName: String,
        publicKey: String,
        signature: String,
        issueDeviceToken: Bool? = false
    ) {
        self.pairingId = pairingId
        self.pairingCode = pairingCode
        self.deviceName = deviceName
        self.publicKey = publicKey
        self.signature = signature
        self.issueDeviceToken = issueDeviceToken
    }
}

/// 已配对设备的非敏感元数据，严格对齐 #22 `PairedDeviceView`。
public struct PairedDeviceView: Codable, Sendable, Equatable, Identifiable {
    public let deviceId: String
    public let deviceName: String
    public let publicKey: String
    public let scopes: [DeviceScope]
    public let allowedGroups: [String]
    public let pairedAt: String
    public let lastSeenAt: String?
    public let revokedAt: String?

    public enum CodingKeys: String, CodingKey {
        case deviceId = "device_id"
        case deviceName = "device_name"
        case publicKey = "public_key"
        case scopes
        case allowedGroups = "allowed_groups"
        case pairedAt = "paired_at"
        case lastSeenAt = "last_seen_at"
        case revokedAt = "revoked_at"
    }

    public init(
        deviceId: String,
        deviceName: String,
        publicKey: String,
        scopes: [DeviceScope],
        allowedGroups: [String],
        pairedAt: String,
        lastSeenAt: String? = nil,
        revokedAt: String? = nil
    ) {
        self.deviceId = deviceId
        self.deviceName = deviceName
        self.publicKey = publicKey
        self.scopes = scopes
        self.allowedGroups = allowedGroups
        self.pairedAt = pairedAt
        self.lastSeenAt = lastSeenAt
        self.revokedAt = revokedAt
    }

    public var id: String { deviceId }
    public var isRevoked: Bool { revokedAt != nil }
}

/// 配对兑换响应，严格对齐 #22/#23 `PairingExchangeResponse`（当 `issue_device_token: false` 时 `device_token` 可省略）。
public struct PairingExchangeResponse: Codable, Sendable, Equatable {
    public let hostId: String
    public let device: PairedDeviceView
    public let deviceToken: String

    public enum CodingKeys: String, CodingKey {
        case hostId = "host_id"
        case device
        case deviceToken = "device_token"
    }

    public init(hostId: String, device: PairedDeviceView, deviceToken: String = "") {
        self.hostId = hostId
        self.device = device
        self.deviceToken = deviceToken
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.hostId = try container.decode(String.self, forKey: .hostId)
        self.device = try container.decode(PairedDeviceView.self, forKey: .device)
        self.deviceToken = try container.decodeIfPresent(String.self, forKey: .deviceToken) ?? ""
    }
}

/// 推送平台枚举，严格对齐 #22 `PushPlatform`。
public enum PushPlatform: String, Codable, Sendable, Hashable {
    case apns
    case fcm
    case webPush = "web_push"
}

/// Wake-only 推送注册请求，严格对齐 #22 `PushDeviceRegisterRequest`。
public struct PushDeviceRegisterRequest: Codable, Sendable, Equatable {
    public let platform: PushPlatform
    public let deviceToken: String
    public let deviceId: String?
    public let sandbox: Bool

    public enum CodingKeys: String, CodingKey {
        case platform
        case deviceToken = "device_token"
        case deviceId = "device_id"
        case sandbox
    }

    public init(
        platform: PushPlatform = .apns,
        deviceToken: String,
        deviceId: String? = nil,
        sandbox: Bool = false
    ) {
        self.platform = platform
        self.deviceToken = deviceToken
        self.deviceId = deviceId
        self.sandbox = sandbox
    }
}

/// Wake-only 推送注册回执视图，对齐 #22 `PushDeviceView`。
public struct PushDeviceView: Codable, Sendable, Equatable {
    public let pushDeviceId: String
    public let deviceId: String?
    public let platform: PushPlatform
    public let sandbox: Bool
    public let registeredAt: String
    public let updatedAt: String

    public enum CodingKeys: String, CodingKey {
        case pushDeviceId = "push_device_id"
        case deviceId = "device_id"
        case platform
        case sandbox
        case registeredAt = "registered_at"
        case updatedAt = "updated_at"
    }
}

/// 严格的 wake-only 推送载荷（绝不包含消息正文、组标题或成员名），对齐 #22 `PushWakePayload`。
public struct PushWakePayload: Codable, Sendable, Equatable {
    public let hostId: String
    public let eventKind: NeedsYouKind

    public enum CodingKeys: String, CodingKey {
        case hostId = "host_id"
        case eventKind = "event_kind"
    }

    public init(hostId: String, eventKind: NeedsYouKind) {
        self.hostId = hostId
        self.eventKind = eventKind
    }
}

/// 离线幂等操作回执，对齐 #22 `IdempotentActionReceipt`。
public struct IdempotentActionReceipt: Codable, Sendable, Equatable {
    public let idempotencyKey: String
    public let action: String
    public let replayed: Bool
    public let receipt: JSONValue
    public let recordedAt: String
    /// 当底层核心（如 Rust `cccc-client-core`）将操作持久化为离线待重放而非即时送达时为 `true`。
    public let isQueued: Bool

    public enum CodingKeys: String, CodingKey {
        case idempotencyKey = "idempotency_key"
        case action
        case replayed
        case receipt
        case recordedAt = "recorded_at"
    }

    public init(
        idempotencyKey: String,
        action: String,
        replayed: Bool,
        receipt: JSONValue = .object([:]),
        recordedAt: String = ISO8601DateParser.format(),
        isQueued: Bool = false
    ) {
        self.idempotencyKey = idempotencyKey
        self.action = action
        self.replayed = replayed
        self.receipt = receipt
        self.recordedAt = recordedAt
        self.isQueued = isQueued
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.idempotencyKey = try container.decode(String.self, forKey: .idempotencyKey)
        self.action = try container.decode(String.self, forKey: .action)
        self.replayed = try container.decodeIfPresent(Bool.self, forKey: .replayed) ?? false
        self.receipt = try container.decodeIfPresent(JSONValue.self, forKey: .receipt) ?? .object([:])
        self.recordedAt = try container.decodeIfPresent(String.self, forKey: .recordedAt)
            ?? ISO8601DateParser.format()
        self.isQueued = false
    }
}
