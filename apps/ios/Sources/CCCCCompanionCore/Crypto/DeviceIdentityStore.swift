import CryptoKit
import Foundation
import Security

/// 设备的 Ed25519 签名身份（公钥 32 字节 Base64，签名 64 字节 Base64，与 #22 后端严格对齐）。
public struct DeviceSigningIdentity: Sendable {
    public let privateKeyData: Data
    public let publicKeyBase64: String

    public init(privateKey: Curve25519.Signing.PrivateKey) {
        self.privateKeyData = privateKey.rawRepresentation
        self.publicKeyBase64 = privateKey.publicKey.rawRepresentation.base64EncodedString()
    }

    public init(privateKeyData: Data) throws {
        let key = try Curve25519.Signing.PrivateKey(rawRepresentation: privateKeyData)
        self.init(privateKey: key)
    }

    /// 规范化配对签名材料：`cccc-pair-v1:{pairing_id}:{pairing_code}:{host_id}`。
    public static func pairingSigningMaterial(
        pairingId: String,
        pairingCode: String,
        hostId: String
    ) -> Data {
        Data("cccc-pair-v1:\(pairingId):\(pairingCode):\(hostId)".utf8)
    }

    /// 规范化请求签名材料：`cccc-req-v1\n{METHOD}\n{path_and_query}\n{timestamp}`。
    public static func requestSigningMaterial(
        method: String,
        pathAndQuery: String,
        timestamp: Int64
    ) -> Data {
        let normalizedMethod = method.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        let normalizedPath = pathAndQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        return Data("cccc-req-v1\n\(normalizedMethod)\n\(normalizedPath)\n\(timestamp)".utf8)
    }

    public func signPairing(
        pairingId: String,
        pairingCode: String,
        hostId: String
    ) throws -> String {
        let key = try Curve25519.Signing.PrivateKey(rawRepresentation: privateKeyData)
        let material = Self.pairingSigningMaterial(
            pairingId: pairingId,
            pairingCode: pairingCode,
            hostId: hostId
        )
        let signature = try key.signature(for: material)
        return signature.base64EncodedString()
    }

    public func signRequest(
        method: String,
        pathAndQuery: String,
        timestamp: Int64
    ) throws -> String {
        let key = try Curve25519.Signing.PrivateKey(rawRepresentation: privateKeyData)
        let material = Self.requestSigningMaterial(
            method: method,
            pathAndQuery: pathAndQuery,
            timestamp: timestamp
        )
        let signature = try key.signature(for: material)
        return signature.base64EncodedString()
    }

    /// 验签辅助（供本地自检与单元测试使用）。
    public static func verify(
        publicKeyBase64: String,
        signatureBase64: String,
        message: Data
    ) -> Bool {
        guard let pubData = Data(base64Encoded: publicKeyBase64),
              let sigData = Data(base64Encoded: signatureBase64),
              let publicKey = try? Curve25519.Signing.PublicKey(rawRepresentation: pubData)
        else {
            return false
        }
        return publicKey.isValidSignature(sigData, for: message)
    }
}

/// 凭据安全存储抽象（生产环境使用系统 Keychain，单测可注入内存实现）。
public protocol SecretStore: Sendable {
    func readSecret(account: String) -> Data?
    func readSecretThrowing(account: String) throws -> Data?
    func writeSecret(_ data: Data, account: String) throws
    func deleteSecret(account: String)
    func deleteSecretThrowing(account: String) throws
}

public extension SecretStore {
    func readSecretThrowing(account: String) throws -> Data? {
        readSecret(account: account)
    }

    func deleteSecretThrowing(account: String) throws {
        deleteSecret(account: account)
    }
}

/// 基于系统 Keychain 的隔离凭据存储（凭据绝不落盘明文，支持主 App 与 NotificationServiceExtension 共享 access group，并在未签名/模拟器环境下优雅回退）。
public final class KeychainSecretStore: SecretStore, @unchecked Sendable {
    public static let infoPlistAccessGroupKey = "CCCCKeychainAccessGroup"

    private let service: String
    private let accessGroup: String?

    public init(
        service: String = "io.cccc.companion.secrets",
        accessGroup: String? = KeychainSecretStore.resolveBundleAccessGroup()
    ) {
        self.service = service
        self.accessGroup = Self.sanitizeAccessGroup(accessGroup)
    }

    public static func resolveBundleAccessGroup(bundle: Bundle = .main) -> String? {
        let raw = bundle.object(forInfoDictionaryKey: infoPlistAccessGroupKey) as? String
        return sanitizeAccessGroup(raw)
    }

    public static func sanitizeAccessGroup(_ raw: String?) -> String? {
        guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
              !trimmed.isEmpty,
              !trimmed.contains("$("),
              !trimmed.hasPrefix(".")
        else {
            return nil
        }
        return trimmed
    }

    public func readSecret(account: String) -> Data? {
        try? readSecretThrowing(account: account)
    }

    /// 区分「无记录（返回 nil）」与「Keychain 被锁定/不可访问（抛错）」，满足 Rust `SecureStore::load` 契约。
    public func readSecretThrowing(account: String) throws -> Data? {
        if let accessGroup {
            let (sharedData, status) = readItemWithStatus(account: account, accessGroup: accessGroup)
            if status == errSecSuccess {
                return sharedData
            }
            if status != errSecItemNotFound && status != errSecMissingEntitlement {
                throw keychainError(operation: "read", status: status)
            }
        }

        let (fallbackData, status) = readItemWithStatus(account: account, accessGroup: nil)
        if status == errSecSuccess {
            return fallbackData
        }
        if status == errSecItemNotFound {
            return nil
        }
        throw keychainError(operation: "read", status: status)
    }

    public func writeSecret(_ data: Data, account: String) throws {
        if let accessGroup {
            let status = writeItem(data, account: account, accessGroup: accessGroup)
            if status == errSecSuccess {
                return
            }
            // 未签名/模拟器缺少 keychain-access-groups entitlement 时优雅回退到默认隔离区
            if status != errSecMissingEntitlement {
                throw NSError(
                    domain: NSOSStatusErrorDomain,
                    code: Int(status),
                    userInfo: [NSLocalizedDescriptionKey: "Keychain write failed (\(status))"]
                )
            }
        }

        let fallbackStatus = writeItem(data, account: account, accessGroup: nil)
        guard fallbackStatus == errSecSuccess else {
            throw NSError(
                domain: NSOSStatusErrorDomain,
                code: Int(fallbackStatus),
                userInfo: [NSLocalizedDescriptionKey: "Keychain write failed (\(fallbackStatus))"]
            )
        }
    }

    public func deleteSecret(account: String) {
        try? deleteSecretThrowing(account: account)
    }

    public func deleteSecretThrowing(account: String) throws {
        if let accessGroup {
            let status = SecItemDelete(baseQuery(account: account, accessGroup: accessGroup) as CFDictionary)
            if status != errSecSuccess && status != errSecItemNotFound && status != errSecMissingEntitlement {
                throw keychainError(operation: "delete", status: status)
            }
        }
        let fallbackStatus = SecItemDelete(baseQuery(account: account, accessGroup: nil) as CFDictionary)
        if fallbackStatus != errSecSuccess && fallbackStatus != errSecItemNotFound {
            throw keychainError(operation: "delete", status: fallbackStatus)
        }
    }

    private func readItemWithStatus(account: String, accessGroup: String?) -> (Data?, OSStatus) {
        var query = baseQuery(account: account, accessGroup: accessGroup)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        return (status == errSecSuccess ? (result as? Data) : nil, status)
    }

    private func keychainError(operation: String, status: OSStatus) -> NSError {
        NSError(
            domain: NSOSStatusErrorDomain,
            code: Int(status),
            userInfo: [NSLocalizedDescriptionKey: "Keychain \(operation) failed (\(status))"]
        )
    }

    private func writeItem(_ data: Data, account: String, accessGroup: String?) -> OSStatus {
        let deleteQuery = baseQuery(account: account, accessGroup: accessGroup)
        SecItemDelete(deleteQuery as CFDictionary)
        var query = deleteQuery
        query[kSecValueData as String] = data
        query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(query as CFDictionary, nil)
    }

    private func baseQuery(account: String, accessGroup: String?) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        if let accessGroup, !accessGroup.isEmpty {
            query[kSecAttrAccessGroup as String] = accessGroup
        }
        return query
    }
}

/// 内存凭据存储（用于预览与自动化单测，避免触碰宿主机 Keychain；支持模拟锁定态）。
public final class InMemorySecretStore: SecretStore, @unchecked Sendable {
    private let lock = NSLock()
    private var storage: [String: Data] = [:]
    private var simulatedFailureMessage: String?

    public init() {}

    public func setSimulatedFailure(_ message: String?) {
        lock.withLock { simulatedFailureMessage = message }
    }

    public func readSecret(account: String) -> Data? {
        try? readSecretThrowing(account: account)
    }

    public func readSecretThrowing(account: String) throws -> Data? {
        try lock.withLock {
            if let message = simulatedFailureMessage {
                throw NSError(
                    domain: "io.cccc.companion.secret_store",
                    code: Int(errSecInteractionNotAllowed),
                    userInfo: [NSLocalizedDescriptionKey: message]
                )
            }
            return storage[account]
        }
    }

    public func writeSecret(_ data: Data, account: String) throws {
        try lock.withLock {
            if let message = simulatedFailureMessage {
                throw NSError(
                    domain: "io.cccc.companion.secret_store",
                    code: Int(errSecInteractionNotAllowed),
                    userInfo: [NSLocalizedDescriptionKey: message]
                )
            }
            storage[account] = data
        }
    }

    public func deleteSecret(account: String) {
        try? deleteSecretThrowing(account: account)
    }

    public func deleteSecretThrowing(account: String) throws {
        try lock.withLock {
            if let message = simulatedFailureMessage {
                throw NSError(
                    domain: "io.cccc.companion.secret_store",
                    code: Int(errSecInteractionNotAllowed),
                    userInfo: [NSLocalizedDescriptionKey: message]
                )
            }
            _ = storage.removeValue(forKey: account)
        }
    }
}

/// 管理本机 Ed25519 设备身份与每个已配对 Host 的 bearer token。
public final class DeviceIdentityStore: Sendable {
    private static let identityAccount = "device.ed25519.private_key"
    private let secretStore: any SecretStore

    public init(secretStore: any SecretStore = KeychainSecretStore()) {
        self.secretStore = secretStore
    }

    public func loadOrCreateIdentity() throws -> DeviceSigningIdentity {
        if let existing = secretStore.readSecret(account: Self.identityAccount),
           let identity = try? DeviceSigningIdentity(privateKeyData: existing)
        {
            return identity
        }
        let fresh = DeviceSigningIdentity(privateKey: Curve25519.Signing.PrivateKey())
        try secretStore.writeSecret(fresh.privateKeyData, account: Self.identityAccount)
        return fresh
    }

    public func saveDeviceToken(_ token: String, for hostId: String) throws {
        try secretStore.writeSecret(Data(token.utf8), account: tokenAccount(for: hostId))
    }

    public func loadDeviceToken(for hostId: String) -> String? {
        guard let data = secretStore.readSecret(account: tokenAccount(for: hostId)) else {
            return nil
        }
        return String(data: data, encoding: .utf8)
    }

    public func deleteDeviceToken(for hostId: String) {
        secretStore.deleteSecret(account: tokenAccount(for: hostId))
    }

    private func tokenAccount(for hostId: String) -> String {
        "host.bearer_token.\(hostId)"
    }
}
