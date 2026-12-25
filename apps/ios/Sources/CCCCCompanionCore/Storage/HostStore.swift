import Foundation

/// App Group 共享路径常量，供主 App、Notification Service Extension 与 Widget Extension 共同使用。
public enum CompanionAppGroup {
    public static let identifier = "group.io.cccc.companion"

    public static func sharedDirectoryURL(fileManager: FileManager = .default) -> URL {
        if let container = fileManager.containerURL(forSecurityApplicationGroupIdentifier: identifier) {
            return container
        }
        let appSupport = fileManager.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? fileManager.temporaryDirectory
        let fallback = appSupport.appendingPathComponent("CCCCCompanion", isDirectory: true)
        try? fileManager.createDirectory(at: fallback, withIntermediateDirectories: true)
        return fallback
    }
}

/// 持久化管理已配对的 Host 列表（非敏感元数据落盘 JSON；token 与私钥由 `DeviceIdentityStore` 隔离存 Keychain）。
public actor HostStore {
    private let fileURL: URL
    private let encoder: JSONEncoder
    private let decoder: JSONDecoder

    public init(directoryURL: URL? = nil) {
        let base = directoryURL ?? CompanionAppGroup.sharedDirectoryURL()
        self.fileURL = base.appendingPathComponent("hosts.json")
        self.encoder = JSONEncoder()
        self.encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        self.encoder.dateEncodingStrategy = .iso8601
        self.decoder = JSONDecoder()
        self.decoder.dateDecodingStrategy = .iso8601
    }

    public func loadHosts() -> [HostRecord] {
        guard let data = try? Data(contentsOf: fileURL),
              let records = try? decoder.decode([HostRecord].self, from: data)
        else {
            return []
        }
        return records
    }

    public func saveHosts(_ hosts: [HostRecord]) throws {
        try FileManager.default.createDirectory(
            at: fileURL.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        let data = try encoder.encode(hosts)
        try data.write(to: fileURL, options: [.atomic])
    }

    public func upsert(_ host: HostRecord) throws -> [HostRecord] {
        var hosts = loadHosts()
        if let idx = hosts.firstIndex(where: { $0.hostId == host.hostId }) {
            hosts[idx] = host
        } else {
            hosts.append(host)
        }
        try saveHosts(hosts)
        return hosts
    }

    public func remove(hostId: String) throws -> [HostRecord] {
        var hosts = loadHosts()
        hosts.removeAll { $0.hostId == hostId }
        try saveHosts(hosts)
        return hosts
    }
}
