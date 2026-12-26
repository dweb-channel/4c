import Foundation

/// 与 #22 `cccc_contracts::needs_you::NeedsYouKind` 严格对齐的紧急分类。
public enum NeedsYouKind: String, Codable, Sendable, Hashable, CaseIterable {
    case waitingApproval = "waiting_approval"
    case waitingReply = "waiting_reply"
    case memberError = "member_error"
    case doneUnread = "done_unread"

    /// 与后端一致的优先级排序权重（数值越小越靠前）。
    public var priorityRank: Int {
        switch self {
        case .waitingApproval: return 0
        case .waitingReply: return 1
        case .memberError: return 2
        case .doneUnread: return 3
        }
    }

    public var shortLabel: String {
        switch self {
        case .waitingApproval: return L10n.t("kind.approval")
        case .waitingReply: return L10n.t("kind.reply")
        case .memberError: return L10n.t("kind.error")
        case .doneUnread: return L10n.t("kind.done")
        }
    }

    public var systemImage: String {
        switch self {
        case .waitingApproval: return "checkmark.shield"
        case .waitingReply: return "bubble.left.and.exclamationmark.bubble.right"
        case .memberError: return "exclamationmark.triangle"
        case .doneUnread: return "checkmark.circle"
        }
    }

    /// 所属主分组：Needs you vs Settled（Working 由活跃运行中 Group 汇总呈现）。
    public var defaultBucket: InboxSectionBucket {
        switch self {
        case .waitingApproval, .waitingReply, .memberError:
            return .needsYou
        case .doneUnread:
            return .settled
        }
    }
}

/// 跨 Host 首页收件箱的三个核心分组。
public enum InboxSectionBucket: String, Codable, Sendable, CaseIterable, Identifiable {
    case needsYou = "needs_you"
    case working = "working"
    case settled = "settled"

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .needsYou: return L10n.t("bucket.needs_you")
        case .working: return L10n.t("bucket.working")
        case .settled: return L10n.t("bucket.settled")
        }
    }
}

/// 强类型多选项结构，从 `NeedsYouItem.actionPayload` 解析。
public struct QuickOption: Codable, Sendable, Hashable, Identifiable {
    public let id: String
    public let label: String
    public let consequence: String?
    public let isRecommended: Bool

    public init(id: String, label: String, consequence: String? = nil, isRecommended: Bool = false) {
        self.id = id
        self.label = label
        self.consequence = consequence
        self.isRecommended = isRecommended
    }
}

/// 可序列化且线程安全的通用 JSON 值，对齐 Rust `serde_json::Value`。
public enum JSONValue: Sendable, Hashable, Codable {
    case null
    case bool(Bool)
    case integer(Int64)
    case number(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() {
            self = .null
        } else if let boolValue = try? container.decode(Bool.self) {
            self = .bool(boolValue)
        } else if let intValue = try? container.decode(Int64.self) {
            self = .integer(intValue)
        } else if let doubleValue = try? container.decode(Double.self) {
            self = .number(doubleValue)
        } else if let stringValue = try? container.decode(String.self) {
            self = .string(stringValue)
        } else if let arrayValue = try? container.decode([JSONValue].self) {
            self = .array(arrayValue)
        } else if let objectValue = try? container.decode([String: JSONValue].self) {
            self = .object(objectValue)
        } else {
            throw DecodingError.dataCorruptedError(
                in: container,
                debugDescription: "Unsupported JSON value"
            )
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null:
            try container.encodeNil()
        case .bool(let value):
            try container.encode(value)
        case .integer(let value):
            try container.encode(value)
        case .number(let value):
            try container.encode(value)
        case .string(let value):
            try container.encode(value)
        case .array(let value):
            try container.encode(value)
        case .object(let value):
            try container.encode(value)
        }
    }

    public var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    public var boolValue: Bool? {
        if case .bool(let value) = self { return value }
        return nil
    }

    public var arrayValue: [JSONValue]? {
        if case .array(let value) = self { return value }
        return nil
    }

    public var objectValue: [String: JSONValue]? {
        if case .object(let value) = self { return value }
        return nil
    }

    public subscript(_ key: String) -> JSONValue? {
        objectValue?[key]
    }
}

/// 跨组轻量关注条目，严格对齐 #22 `NeedsYouItem`（仅含单行摘要与动作参数，不含完整逐字稿）。
public struct NeedsYouItem: Codable, Sendable, Hashable, Identifiable {
    public let hostId: String
    public let groupId: String
    public let actorId: String
    public let kind: NeedsYouKind
    public let since: String
    public let summary: String
    public let actionPayload: JSONValue
    public let resolutionEventId: String?

    public enum CodingKeys: String, CodingKey {
        case hostId = "host_id"
        case groupId = "group_id"
        case actorId = "actor_id"
        case kind
        case since
        case summary
        case actionPayload = "action_payload"
        case resolutionEventId = "resolution_event_id"
    }

    public init(
        hostId: String,
        groupId: String,
        actorId: String,
        kind: NeedsYouKind,
        since: String,
        summary: String,
        actionPayload: JSONValue = .object([:]),
        resolutionEventId: String? = nil
    ) {
        self.hostId = hostId
        self.groupId = groupId
        self.actorId = actorId
        self.kind = kind
        self.since = since
        self.summary = summary
        self.actionPayload = actionPayload
        self.resolutionEventId = resolutionEventId
    }

    /// 跨 Host 唯一稳定标识，用于 SwiftUI 虚拟化列表 diff 与幂等去重。
    public var id: String {
        let anchor = sourceEventId ?? approvalId ?? since
        return "\(hostId)::\(groupId)::\(actorId)::\(kind.rawValue)::\(anchor)"
    }

    public var isResolved: Bool {
        guard let resolutionEventId else { return false }
        return !resolutionEventId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    public var sourceEventId: String? {
        actionPayload["event_id"]?.stringValue
            ?? actionPayload["source_event_id"]?.stringValue
            ?? actionPayload["message_id"]?.stringValue
    }

    public var approvalId: String? {
        actionPayload["request_id"]?.stringValue
            ?? actionPayload["approval_id"]?.stringValue
    }

    public var generation: String? {
        actionPayload["generation"]?.stringValue
    }

    public var interactionKind: String? {
        actionPayload["interaction_kind"]?.stringValue
    }

    public var groupTitleHint: String? {
        actionPayload["group_title"]?.stringValue
    }

    public var detailPrompt: String? {
        actionPayload["question"]?["prompt"]?.stringValue
            ?? actionPayload["prompt"]?.stringValue
            ?? actionPayload["command"]?.stringValue
            ?? actionPayload["title"]?.stringValue
            ?? actionPayload["detail"]?.stringValue
            ?? actionPayload["error"]?.stringValue
    }

    public var toolName: String? {
        actionPayload["tool"]?.stringValue
            ?? actionPayload["tool_name"]?.stringValue
            ?? actionPayload["interaction_kind"]?.stringValue
    }

    /// 解析可选的快捷选项列表（同时兼容顶层 `options` 与 #22 `action_payload.question.options`）。
    public var quickOptions: [QuickOption] {
        let questionContainer = actionPayload["question"] ?? actionPayload
        guard let rawOptions = questionContainer["options"]?.arrayValue
            ?? actionPayload["options"]?.arrayValue
        else { return [] }
        let recommendedId = questionContainer["recommended"]?["option_id"]?.stringValue
            ?? actionPayload["recommended"]?["option_id"]?.stringValue
            ?? actionPayload["recommended_option_id"]?.stringValue
        let fallbackLabels = ["A", "B", "C", "D"]
        return rawOptions.enumerated().compactMap { index, element in
            if let text = element.stringValue, !text.isEmpty {
                let optId = index < fallbackLabels.count ? fallbackLabels[index] : "\(index + 1)"
                return QuickOption(id: optId, label: text, isRecommended: optId == recommendedId)
            }
            guard let dict = element.objectValue,
                  let label = dict["label"]?.stringValue,
                  !label.isEmpty
            else {
                return nil
            }
            let optId = dict["id"]?.stringValue
                ?? dict["option_id"]?.stringValue
                ?? (index < fallbackLabels.count ? fallbackLabels[index] : "\(index + 1)")
            let consequence = dict["consequence"]?.stringValue
            let rec = (dict["recommended"]?.boolValue ?? false) || (optId == recommendedId)
            return QuickOption(id: optId, label: label, consequence: consequence, isRecommended: rec)
        }
    }

    public var sinceDate: Date? {
        ISO8601DateParser.parse(since)
    }

    /// 供首页列表、详情标题与小组件使用的干净展示摘要：
    /// 自动折叠换行/前导空白、剥离行内 Markdown 符号，并在 `summary` 为空时依次回退 `detailPrompt` 与本地化兜底文案。
    public var displaySummary: String {
        NeedsYouSummaryFormatter.plainSummary(
            summary: summary,
            fallbackPrompt: detailPrompt,
            kind: kind
        )
    }
}

/// 轻量列表摘要清洗器：只去除列表标题里的视觉噪音（前导空行、换行、粗体/反引号/链接语法），不改动原始数据。
public enum NeedsYouSummaryFormatter {
    public static func plainSummary(
        summary: String,
        fallbackPrompt: String? = nil,
        kind: NeedsYouKind
    ) -> String {
        let primary = clean(summary)
        if !primary.isEmpty { return primary }
        if let fallbackPrompt {
            let secondary = clean(fallbackPrompt)
            if !secondary.isEmpty { return secondary }
        }
        switch kind {
        case .waitingApproval:
            return L10n.t("notify.fallback_approval")
        case .waitingReply:
            return L10n.t("notify.fallback_reply")
        case .memberError:
            return L10n.t("notify.fallback_error")
        case .doneUnread:
            return L10n.t("notify.fallback_done")
        }
    }

    public static func clean(_ raw: String) -> String {
        let firstNonEmptyLine = raw
            .split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first(where: { !$0.isEmpty }) ?? ""
        guard !firstNonEmptyLine.isEmpty else { return "" }

        var text = stripLeadingMarkdownMarker(firstNonEmptyLine)
        text = stripMarkdownLinks(text)
        text = stripPairedMarker("**", in: text)
        text = stripPairedMarker("__", in: text)
        text = stripPairedMarker("~~", in: text)
        text = stripPairedMarker("`", in: text)
        return collapseWhitespace(text)
    }

    private static func stripLeadingMarkdownMarker(_ line: String) -> String {
        var result = line
        // 剥离行首标题/引用/无序列表前缀（如 `## `、`> `、`- `）
        while let first = result.first, first == "#" || first == ">" {
            result.removeFirst()
            result = result.trimmingCharacters(in: .whitespaces)
        }
        if result.hasPrefix("- ") || result.hasPrefix("* ") {
            result.removeFirst(2)
            result = result.trimmingCharacters(in: .whitespaces)
        }
        return result
    }

    /// 将 `[label](url)` 收敛为可读的 `label`。
    private static func stripMarkdownLinks(_ input: String) -> String {
        var output = input
        while let openBracket = output.firstIndex(of: "["),
              let closeBracket = output[openBracket...].firstIndex(of: "]")
        {
            let afterBracket = output.index(after: closeBracket)
            guard afterBracket < output.endIndex,
                  output[afterBracket] == "(",
                  let closeParen = output[afterBracket...].firstIndex(of: ")")
            else {
                break
            }
            let label = output[output.index(after: openBracket)..<closeBracket]
            output.replaceSubrange(openBracket...closeParen, with: label)
        }
        return output
    }

    private static func stripPairedMarker(_ marker: String, in input: String) -> String {
        guard input.contains(marker) else { return input }
        var output = ""
        var cursor = input.startIndex
        while cursor < input.endIndex {
            guard let start = input.range(of: marker, range: cursor..<input.endIndex) else {
                output.append(contentsOf: input[cursor...])
                break
            }
            let contentStart = start.upperBound
            guard contentStart < input.endIndex,
                  let end = input.range(of: marker, range: contentStart..<input.endIndex)
            else {
                output.append(contentsOf: input[cursor...])
                break
            }
            output.append(contentsOf: input[cursor..<start.lowerBound])
            output.append(contentsOf: input[contentStart..<end.lowerBound])
            cursor = end.upperBound
        }
        return output
    }

    private static func collapseWhitespace(_ input: String) -> String {
        input
            .split(whereSeparator: { $0.isWhitespace })
            .joined(separator: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// 组级轻量计数器，对齐 #22 `GroupNeedsYouCounts`。
public struct GroupNeedsYouCounts: Codable, Sendable, Hashable, Identifiable {
    public let groupId: String
    public let title: String
    public let unreadCount: Int
    public let runningCount: Int
    public let needsYouCount: Int

    public enum CodingKeys: String, CodingKey {
        case groupId = "group_id"
        case title
        case unreadCount = "unread_count"
        case runningCount = "running_count"
        case needsYouCount = "needs_you_count"
    }

    public init(
        groupId: String,
        title: String,
        unreadCount: Int,
        runningCount: Int,
        needsYouCount: Int
    ) {
        self.groupId = groupId
        self.title = title
        self.unreadCount = unreadCount
        self.runningCount = runningCount
        self.needsYouCount = needsYouCount
    }

    public var id: String { groupId }
}

/// 单 Host 跨组聚合快照，对齐 #22 `NeedsYouSummary`。
public struct NeedsYouSummary: Codable, Sendable, Equatable {
    public let hostId: String
    public let generatedAt: String
    public let totalCount: Int
    public let items: [NeedsYouItem]
    public let groups: [GroupNeedsYouCounts]

    public enum CodingKeys: String, CodingKey {
        case hostId = "host_id"
        case generatedAt = "generated_at"
        case totalCount = "total_count"
        case items
        case groups
    }

    public init(
        hostId: String,
        generatedAt: String,
        totalCount: Int,
        items: [NeedsYouItem],
        groups: [GroupNeedsYouCounts]
    ) {
        self.hostId = hostId
        self.generatedAt = generatedAt
        self.totalCount = totalCount
        self.items = items
        self.groups = groups
    }
}

/// 支持带微秒与不带微秒的 RFC3339 / ISO8601 解析工具。
public enum ISO8601DateParser {
    public static func parse(_ string: String) -> Date? {
        let withFraction = ISO8601DateFormatter()
        withFraction.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let date = withFraction.date(from: string) {
            return date
        }
        let standard = ISO8601DateFormatter()
        standard.formatOptions = [.withInternetDateTime]
        return standard.date(from: string)
    }

    public static func format(_ date: Date = Date()) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return formatter.string(from: date)
    }
}
