import Foundation

/// 本地非敏感 UI 偏好与草稿持久化存储（隔离于 Keychain 凭据）：
/// - 按条目/按群未发送草稿（`reply_drafts.json`）；
/// - 按群上次选中的收件人（`chat_recipients.json`）；
/// - 用户自定义主机别名（`host_aliases.json`，合并 Rust 核心主机快照时优先保留）。
public struct CompanionPreferencesStore: Sendable {
    private let baseDirectoryURL: URL?

    public init(directoryURL: URL? = nil) {
        self.baseDirectoryURL = directoryURL
    }

    private var resolvedDirectory: URL {
        baseDirectoryURL ?? CompanionAppGroup.sharedDirectoryURL()
    }

    private var draftsFileURL: URL {
        resolvedDirectory.appendingPathComponent("reply_drafts.json")
    }

    private var recipientsFileURL: URL {
        resolvedDirectory.appendingPathComponent("chat_recipients.json")
    }

    private var hostAliasesFileURL: URL {
        resolvedDirectory.appendingPathComponent("host_aliases.json")
    }

    public func loadDrafts() -> [String: String] {
        loadDictionary(from: draftsFileURL)
    }

    public func saveDrafts(_ drafts: [String: String]) {
        saveDictionary(drafts, to: draftsFileURL)
    }

    public func loadLastRecipients() -> [String: String] {
        loadDictionary(from: recipientsFileURL)
    }

    public func saveLastRecipients(_ recipients: [String: String]) {
        saveDictionary(recipients, to: recipientsFileURL)
    }

    public func loadHostAliases() -> [String: String] {
        loadDictionary(from: hostAliasesFileURL)
    }

    public func saveHostAliases(_ aliases: [String: String]) {
        saveDictionary(aliases, to: hostAliasesFileURL)
    }

    private func loadDictionary(from url: URL) -> [String: String] {
        guard let data = try? Data(contentsOf: url),
              let decoded = try? JSONDecoder().decode([String: String].self, from: data)
        else { return [:] }
        return decoded
    }

    private func saveDictionary(_ value: [String: String], to url: URL) {
        guard let data = try? JSONEncoder().encode(value) else { return }
        try? FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        try? data.write(to: url, options: [.atomic])
    }
}
