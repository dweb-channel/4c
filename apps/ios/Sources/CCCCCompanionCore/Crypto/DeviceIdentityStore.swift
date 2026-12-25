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
    func writeSecret(_ data: Data, account: String) throws
    func deleteSecret(account: String)
}

/// 基于系统 Keychain 的隔离凭据存储（凭据绝不落盘明文，支持 App Group 扩展共享）。
public final class KeychainSecretStore: SecretStore, @unchecked Sendable {
    private let service: String
    private let accessGroup: String?

    public init(service: String = "io.cccc.companion.secrets", accessGroup: String? = nil) {
        self.service = service
        self.accessGroup = accessGroup
    }

    public func readSecret(account: String) -> Data? {
        var query = baseQuery(account: account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        guard status == errSecSuccess else { return nil }
        return result as? Data
    }

    public func writeSecret(_ data: Data, account: String) throws {
        deleteSecret(account: account)
        var query = baseQuery(account: account)
        query[kSecValueData as String] = data
        query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(query as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw NSError(
                domain: NSOSStatusErrorDomain,
                code: Int(status),
                userInfo: [NSLocalizedDescriptionKey: "Keychain write failed (\(status))"]
            )
        }
    }

    public func deleteSecret(account: String) {
        let query = baseQuery(account: account)
        SecItemDelete(query as CFDictionary)
    }

    private func baseQuery(account: String) -> [String: Any] {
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

/// 内存凭据存储（用于预览与自动化单测，避免触碰宿主机 Keychain）。
public final class InMemorySecretStore: SecretStore, @unchecked Sendable {
    private let lock = NSLock()
    private var storage: [String: Data] = [:]

    public init() {}

    public func readSecret(account: String) -> Data? {
        lock.withLock { storage[account] }
    }

    public func writeSecret(_ data: Data, account: String) throws {
        lock.withLock { storage[account] = data }
    }

    public func deleteSecret(account: String) {
        lock.withLock { _ = storage.removeValue(forKey: account) }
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
