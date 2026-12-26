import Foundation

/// 解析 Host 生成的配对二维码内容：
/// 1. 优先支持 #22 标准 JSON `qr_payload`
/// 2. 兼容 `cccc://pair?...` URI 形式（方便未来深度链接或通用链接）
public enum QRPairingParser {
    public static func parse(_ rawString: String) throws -> DevicePairingPayload {
        let trimmed = rawString.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            throw ClientCoreError.invalidPairingPayload("Empty QR code content.")
        }

        if trimmed.hasPrefix("{") {
            return try parseJSON(trimmed)
        }

        if let url = URL(string: trimmed),
           let scheme = url.scheme?.lowercased(),
           scheme == "cccc" || scheme == "https" || scheme == "http"
        {
            return try parseURL(url)
        }

        throw ClientCoreError.invalidPairingPayload("Unrecognized CCCC pairing format.")
    }

    private static func parseJSON(_ jsonString: String) throws -> DevicePairingPayload {
        guard let data = jsonString.data(using: .utf8) else {
            throw ClientCoreError.invalidPairingPayload("Invalid UTF-8 payload.")
        }
        let decoder = JSONDecoder()
        let payload: DevicePairingPayload
        do {
            payload = try decoder.decode(DevicePairingPayload.self, from: data)
        } catch {
            throw ClientCoreError.invalidPairingPayload("Missing required pairing fields.")
        }
        try validate(payload)
        return payload
    }

    private static func parseURL(_ url: URL) throws -> DevicePairingPayload {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let items = components.queryItems
        else {
            throw ClientCoreError.invalidPairingPayload("Pairing link has no parameters.")
        }
        let query = Dictionary(
            items.compactMap { item -> (String, String)? in
                guard let value = item.value else { return nil }
                return (item.name, value)
            },
            uniquingKeysWith: { _, latest in latest }
        )

        if let embeddedJSON = query["payload"], embeddedJSON.hasPrefix("{") {
            return try parseJSON(embeddedJSON)
        }

        guard let hostId = query["host_id"], !hostId.isEmpty,
              let hostPublicKey = query["host_public_key"], !hostPublicKey.isEmpty,
              let pairingId = query["pairing_id"], !pairingId.isEmpty,
              let pairingCode = query["pairing_code"], !pairingCode.isEmpty
        else {
            throw ClientCoreError.invalidPairingPayload("Pairing link is missing required fields.")
        }

        let expiresAt = query["expires_at"] ?? ISO8601DateParser.format(Date().addingTimeInterval(300))
        let version = Int(query["v"] ?? "1") ?? 1
        let baseURL = query["base_url"].flatMap(URL.init(string:))
            ?? query["endpoint"].flatMap(URL.init(string:))
        let relayURL = query["relay_url"].flatMap(URL.init(string:))
        let hostE2eePublicKey = query["host_e2ee_public_key"]
        let scopes: [DeviceScope]? = query["scopes"]?
            .split(separator: ",")
            .compactMap { DeviceScope(rawValue: String($0).trimmingCharacters(in: .whitespaces)) }

        let payload = DevicePairingPayload(
            version: version,
            hostId: hostId,
            hostPublicKey: hostPublicKey,
            pairingId: pairingId,
            pairingCode: pairingCode,
            expiresAt: expiresAt,
            baseURL: baseURL,
            relayURL: relayURL,
            hostE2eePublicKey: hostE2eePublicKey,
            hostLabel: query["label"],
            scopes: scopes
        )
        try validate(payload)
        return payload
    }

    private static func validate(_ payload: DevicePairingPayload) throws {
        guard payload.version == 1 else {
            throw ClientCoreError.invalidPairingPayload("Unsupported pairing version v\(payload.version).")
        }
        guard !payload.hostId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !payload.pairingId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !payload.pairingCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              (!payload.hostPublicKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                  || !(payload.hostE2eePublicKey?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true))
        else {
            throw ClientCoreError.invalidPairingPayload("Pairing fields cannot be blank.")
        }
        if payload.isExpired {
            throw ClientCoreError.pairingExpired
        }
    }
}
