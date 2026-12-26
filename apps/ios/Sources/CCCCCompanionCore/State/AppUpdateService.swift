import Foundation
import Observation

/// 语义化版本 + 可选构建号，支持 `0.1.0`、`v0.2.1`、`ios-v0.2.0`、`ios-v0.1.0+3` 等常见格式。
public struct AppVersion: Comparable, Sendable, Equatable, Hashable {
    public let components: [Int]
    public let build: Int?
    public let normalizedShortVersion: String

    public init?(shortVersion: String, build: Int? = nil) {
        let trimmed = shortVersion.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }

        // 剥离常见 iOS / Git tag 前缀（如 ios-v0.2.0、ios/0.2.0、v0.2.0）
        var cleaned = trimmed
        for prefix in ["ios-v", "ios/", "ios-", "v", "V"] {
            if cleaned.lowercased().hasPrefix(prefix) {
                cleaned = String(cleaned.dropFirst(prefix.count))
                break
            }
        }

        // 支持 tag 末尾附带 +build（例如 ios-v0.1.0+3）
        var parsedBuild = build
        if let plusIdx = cleaned.firstIndex(of: "+") {
            let buildPart = String(cleaned[cleaned.index(after: plusIdx)...])
            cleaned = String(cleaned[..<plusIdx])
            if parsedBuild == nil, let num = Int(buildPart.trimmingCharacters(in: .whitespacesAndNewlines)) {
                parsedBuild = num
            }
        }

        // 丢弃预发布后缀（如 -beta.1）后再解析纯数字段
        if let dashIdx = cleaned.firstIndex(of: "-") {
            cleaned = String(cleaned[..<dashIdx])
        }

        let parts = cleaned.split(separator: ".").compactMap { Int($0) }
        guard !parts.isEmpty, parts.count == cleaned.split(separator: ".").count else {
            return nil
        }

        self.components = parts
        self.build = parsedBuild
        self.normalizedShortVersion = parts.map(String.init).joined(separator: ".")
    }

    public var displayString: String {
        if let build {
            return "\(normalizedShortVersion) (\(build))"
        }
        return normalizedShortVersion
    }

    public static func < (lhs: AppVersion, rhs: AppVersion) -> Bool {
        let count = max(lhs.components.count, rhs.components.count)
        for index in 0..<count {
            let l = index < lhs.components.count ? lhs.components[index] : 0
            let r = index < rhs.components.count ? rhs.components[index] : 0
            if l != r { return l < r }
        }
        if let lb = lhs.build, let rb = rhs.build, lb != rb {
            return lb < rb
        }
        return false
    }
}

/// 可用的 App 更新元数据。
public struct AppUpdateInfo: Codable, Sendable, Equatable {
    public enum Source: String, Codable, Sendable, Equatable {
        case manifest
        case appStore = "app_store"
        case githubRelease = "github_release"
    }

    public let version: String
    public let build: Int?
    public let releaseNotes: String?
    public let downloadURL: URL?
    public let source: Source

    public init(
        version: String,
        build: Int? = nil,
        releaseNotes: String? = nil,
        downloadURL: URL? = nil,
        source: Source
    ) {
        self.version = version
        self.build = build
        self.releaseNotes = releaseNotes
        self.downloadURL = downloadURL
        self.source = source
    }

    /// 供「暂不提醒」持久化的唯一版本标识。
    public var updateIdentifier: String {
        if let build {
            return "\(version)+\(build)"
        }
        return version
    }

    public var displayVersion: String {
        if let build {
            return "v\(version) (\(build))"
        }
        return "v\(version)"
    }
}

/// 纯解析工具（100% 脱离网络可单测），兼容三种标准公开分发渠道：
/// 1. 自定义 JSON 清单（Info.plist `CCCCUpdateManifestURL`）
/// 2. App Store iTunes Lookup API
/// 3. GitHub Releases（仅匹配 `ios-v*` / `ios/*` 标签，绝不误匹配桌面端版本号）
public enum AppUpdateParser {
    public static func parseManifest(_ data: Data) -> AppUpdateInfo? {
        guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let rawVersion = obj["version"] as? String,
              let parsed = AppVersion(shortVersion: rawVersion)
        else { return nil }

        let explicitBuild: Int?
        if let b = obj["build"] as? Int {
            explicitBuild = b
        } else if let bStr = obj["build"] as? String {
            explicitBuild = Int(bStr.trimmingCharacters(in: .whitespacesAndNewlines))
        } else {
            explicitBuild = parsed.build
        }

        let urlRaw = (obj["url"] as? String)
            ?? (obj["download_url"] as? String)
            ?? (obj["testflight_url"] as? String)
        let notes = firstNonEmptySummary(
            (obj["notes"] as? String) ?? (obj["release_notes"] as? String)
        )

        return AppUpdateInfo(
            version: parsed.normalizedShortVersion,
            build: explicitBuild,
            releaseNotes: notes,
            downloadURL: urlRaw.flatMap(URL.init(string:)),
            source: .manifest
        )
    }

    public static func parseAppStoreLookup(_ data: Data) -> AppUpdateInfo? {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let results = root["results"] as? [[String: Any]],
              let first = results.first,
              let rawVersion = first["version"] as? String,
              let parsed = AppVersion(shortVersion: rawVersion)
        else { return nil }

        let trackURL = (first["trackViewUrl"] as? String).flatMap(URL.init(string:))
        let notes = firstNonEmptySummary(first["releaseNotes"] as? String)
        return AppUpdateInfo(
            version: parsed.normalizedShortVersion,
            build: nil,
            releaseNotes: notes,
            downloadURL: trackURL,
            source: .appStore
        )
    }

    public static func parseGitHubIOSReleases(_ data: Data) -> AppUpdateInfo? {
        guard let releases = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else {
            return nil
        }

        var best: (AppVersion, AppUpdateInfo)?
        for release in releases {
            if (release["draft"] as? Bool) == true { continue }
            guard let tag = release["tag_name"] as? String else { continue }
            let lower = tag.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard lower.hasPrefix("ios-v") || lower.hasPrefix("ios/") || lower.hasPrefix("ios-") else {
                continue
            }
            guard let parsed = AppVersion(shortVersion: tag) else { continue }
            let body = release["body"] as? String
            let htmlURL = (release["html_url"] as? String).flatMap(URL.init(string:))
            let preferredURL = extractTestFlightURL(from: body) ?? htmlURL
            let info = AppUpdateInfo(
                version: parsed.normalizedShortVersion,
                build: parsed.build,
                releaseNotes: firstNonEmptySummary(body),
                downloadURL: preferredURL,
                source: .githubRelease
            )
            if let currentBest = best {
                if parsed > currentBest.0 {
                    best = (parsed, info)
                }
            } else {
                best = (parsed, info)
            }
        }
        return best?.1
    }

    private static func extractTestFlightURL(from text: String?) -> URL? {
        guard let text, !text.isEmpty else { return nil }
        guard let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue) else {
            return nil
        }
        let range = NSRange(text.startIndex..., in: text)
        for match in detector.matches(in: text, options: [], range: range) {
            if let url = match.url, url.host?.lowercased().contains("testflight.apple.com") == true {
                return url
            }
        }
        return nil
    }

    private static func firstNonEmptySummary(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let lines = raw
            .components(separatedBy: .newlines)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty && !$0.hasPrefix("#") }
        guard !lines.isEmpty else { return nil }
        let joined = lines.prefix(2).joined(separator: " ")
        if joined.count > 160 {
            return String(joined.prefix(157)) + "…"
        }
        return joined
    }
}

/// 轻量版本更新检查器（不干扰用户，支持 24 小时静默节流与同版本忽略）：
/// - 静默启动检查失败绝不报错；
/// - 设置页支持随时手动「检查更新」并展示当前版本与直达链接；
/// - 兼容 App Store 与 TestFlight（未指定下载链接时回退打开 TestFlight `itms-beta://`）。
@MainActor
@Observable
public final class AppUpdateChecker {
    public enum Status: Sendable, Equatable {
        case idle
        case checking
        case upToDate(checkedAt: Date)
        case available(AppUpdateInfo)
        case failed(String)
    }

    public static let defaultGitHubReleasesURL = URL(
        string: "https://api.github.com/repos/dweb-channel/4c/releases?per_page=10"
    )!
    public static let testFlightAppURL = URL(string: "itms-beta://")!
    public static let infoPlistManifestKey = "CCCCUpdateManifestURL"
    public static let autoCheckInterval: TimeInterval = 24 * 60 * 60

    public private(set) var status: Status = .idle
    public private(set) var dismissedVersionId: String?
    public private(set) var lastCheckedAt: Date?

    public let currentVersion: AppVersion
    public let bundleId: String
    public let isTestFlightBuild: Bool

    @ObservationIgnored private let manifestURL: URL?
    @ObservationIgnored private let githubReleasesURL: URL?
    @ObservationIgnored private let userDefaults: UserDefaults
    @ObservationIgnored private let fetchData: @Sendable (URL) async throws -> Data

    private static let dismissedKey = "cccc.companion.dismissed_update_version"
    private static let lastCheckedKey = "cccc.companion.last_update_check_at"

    public init(
        currentVersion: AppVersion? = nil,
        bundleId: String? = nil,
        isTestFlightBuild: Bool? = nil,
        manifestURL: URL? = nil,
        githubReleasesURL: URL? = AppUpdateChecker.defaultGitHubReleasesURL,
        userDefaults: UserDefaults = .standard,
        fetchData: (@Sendable (URL) async throws -> Data)? = nil
    ) {
        let info = Bundle.main.infoDictionary
        let shortVer = (info?["CFBundleShortVersionString"] as? String) ?? "0.1.0"
        let buildNum = (info?["CFBundleVersion"] as? String).flatMap(Int.init)
        self.currentVersion = currentVersion
            ?? AppVersion(shortVersion: shortVer, build: buildNum)
            ?? AppVersion(shortVersion: "0.1.0", build: 1)!
        self.bundleId = bundleId ?? Bundle.main.bundleIdentifier ?? "io.cccc.companion"
        self.isTestFlightBuild = isTestFlightBuild ?? Self.detectTestFlightBuild()
        let plistManifest = (info?[Self.infoPlistManifestKey] as? String)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .flatMap { $0.isEmpty ? nil : URL(string: $0) }
        self.manifestURL = manifestURL ?? plistManifest
        self.githubReleasesURL = githubReleasesURL
        self.userDefaults = userDefaults
        self.fetchData = fetchData ?? Self.defaultFetchData

        self.dismissedVersionId = userDefaults.string(forKey: Self.dismissedKey)
        if let ts = userDefaults.object(forKey: Self.lastCheckedKey) as? Double {
            self.lastCheckedAt = Date(timeIntervalSince1970: ts)
        }
    }

    /// 首页可展示的未忽略更新提醒；用户点掉同版本后返回 `nil`。
    public var bannerUpdate: AppUpdateInfo? {
        guard case .available(let info) = status else { return nil }
        guard dismissedVersionId != info.updateIdentifier else { return nil }
        return info
    }

    public var availableUpdate: AppUpdateInfo? {
        guard case .available(let info) = status else { return nil }
        return info
    }

    public var isChecking: Bool {
        status == .checking
    }

    /// 供「前往更新」按钮打开的目标链接（TestFlight 构建若无显式链接则尝试唤起 TestFlight App）。
    public func resolvedActionURL(for info: AppUpdateInfo) -> URL? {
        if let url = info.downloadURL {
            return url
        }
        return isTestFlightBuild ? Self.testFlightAppURL : nil
    }

    public func dismissBanner(for info: AppUpdateInfo) {
        dismissedVersionId = info.updateIdentifier
        userDefaults.set(info.updateIdentifier, forKey: Self.dismissedKey)
    }

    /// 前台启动静默检查（24 小时内只查一次，任何网络失败静默吞掉不打扰用户）。
    public func checkIfNeeded(now: Date = Date()) async {
        if let lastCheckedAt, now.timeIntervalSince(lastCheckedAt) < Self.autoCheckInterval {
            return
        }
        await performCheck(silentOnError: true, now: now)
    }

    /// 用户在设置页主动点击「检查更新」。
    public func checkNow(now: Date = Date()) async {
        await performCheck(silentOnError: false, now: now)
    }

    private func performCheck(silentOnError: Bool, now: Date) async {
        guard status != .checking else { return }
        status = .checking

        var encounteredNetworkError: (any Error)?
        var hadReachableSource = false
        var candidate: AppUpdateInfo?

        // 1. 优先检查可选自定义清单 URL
        if let manifestURL {
            do {
                let data = try await fetchData(manifestURL)
                hadReachableSource = true
                candidate = AppUpdateParser.parseManifest(data)
            } catch {
                encounteredNetworkError = error
            }
        }

        // 2. App Store iTunes Lookup（按当前 Bundle ID 零配置检测正式版）
        if candidate == nil,
           let encodedBundle = bundleId.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed),
           let lookupURL = URL(string: "https://itunes.apple.com/lookup?bundleId=\(encodedBundle)")
        {
            do {
                let data = try await fetchData(lookupURL)
                hadReachableSource = true
                candidate = AppUpdateParser.parseAppStoreLookup(data)
            } catch {
                encounteredNetworkError = error
            }
        }

        // 3. GitHub Releases（仅匹配 ios-v* / ios/* 标签，服务于 TestFlight 与公开内测通知）
        if candidate == nil, let githubReleasesURL {
            do {
                let data = try await fetchData(githubReleasesURL)
                hadReachableSource = true
                candidate = AppUpdateParser.parseGitHubIOSReleases(data)
            } catch let urlError as URLError where urlError.code == .fileDoesNotExist {
                // 仓库未公开或尚未发布 Release（HTTP 404）视为“当前无新版本”，不误报检查失败
                hadReachableSource = true
            } catch {
                encounteredNetworkError = error
            }
        }

        lastCheckedAt = now
        userDefaults.set(now.timeIntervalSince1970, forKey: Self.lastCheckedKey)

        if let candidate,
           let remoteVersion = AppVersion(shortVersion: candidate.version, build: candidate.build),
           remoteVersion > currentVersion
        {
            status = .available(candidate)
            return
        }

        if candidate == nil, !hadReachableSource, let encounteredNetworkError, !silentOnError {
            status = .failed(encounteredNetworkError.localizedDescription)
            return
        }

        status = .upToDate(checkedAt: now)
    }

    private static func detectTestFlightBuild() -> Bool {
        #if os(iOS) && !targetEnvironment(simulator)
        if Bundle.main.path(forResource: "embedded", ofType: "mobileprovision") != nil {
            return true
        }
        #endif
        return false
    }

    private static func defaultFetchData(_ url: URL) async throws -> Data {
        var request = URLRequest(url: url)
        request.timeoutInterval = 8
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("CCCCCompanion-iOS", forHTTPHeaderField: "User-Agent")
        let (data, response) = try await URLSession.shared.data(for: request)
        if let http = response as? HTTPURLResponse {
            if http.statusCode == 404 {
                throw URLError(.fileDoesNotExist)
            }
            if !(200...299).contains(http.statusCode) {
                throw URLError(.badServerResponse)
            }
        }
        return data
    }
}
