import Foundation

/// iOS 伴侣端支持的显示语言：默认跟随系统，支持在 App 内一键切换英文、简体中文、日语（零重启生效，并经 App Group 同步至通知扩展与小组件）。
public enum CompanionLanguage: String, Codable, Sendable, CaseIterable, Identifiable {
    case system
    case en
    case zhHans = "zh-Hans"
    case ja

    public var id: String { rawValue }

    /// 供用户识别的语言名称（非跟随系统选项采用各自母语写法，避免切错语言后找不到切回入口）。
    public var nativeDisplayName: String {
        switch self {
        case .system: return L10n.t("language.system")
        case .en: return "English"
        case .zhHans: return "简体中文"
        case .ja: return "日本語"
        }
    }

    /// 将 `.system` 解析为具体落地的三语之一（中文 → `.zhHans`，日语 → `.ja`，其余 → `.en`）。
    public var resolved: ResolvedLanguage {
        switch self {
        case .en: return .en
        case .zhHans: return .zhHans
        case .ja: return .ja
        case .system:
            return Self.resolveSystemPreferred(Locale.preferredLanguages)
        }
    }

    public var locale: Locale {
        switch resolved {
        case .en: return Locale(identifier: "en")
        case .zhHans: return Locale(identifier: "zh-Hans")
        case .ja: return Locale(identifier: "ja")
        }
    }

    public static func resolveSystemPreferred(_ preferredLanguages: [String]) -> ResolvedLanguage {
        for raw in preferredLanguages {
            let lower = raw.lowercased()
            if lower.hasPrefix("zh") { return .zhHans }
            if lower.hasPrefix("ja") { return .ja }
            if lower.hasPrefix("en") { return .en }
        }
        return .en
    }

    /// 具体落地的三种内置语言。
    public enum ResolvedLanguage: String, Sendable, CaseIterable {
        case en
        case zhHans = "zh-Hans"
        case ja
    }
}

/// 跨进程（主 App / NotificationServiceExtension / WidgetExtension）共享的语言偏好读写与当前活跃语言缓存。
public enum CompanionLanguagePreference {
    private static let defaultsKey = "cccc.companion.preferred_language"
    private static let sharedFileName = "language.txt"
    private static let lock = NSLock()
    private nonisolated(unsafe) static var cachedLanguage: CompanionLanguage?

    public static func current() -> CompanionLanguage {
        if let existing = lock.withLock({ cachedLanguage }) {
            return existing
        }
        let loaded = loadFromStorage()
        lock.withLock { cachedLanguage = loaded }
        return loaded
    }

    public static func set(_ language: CompanionLanguage) {
        lock.withLock { cachedLanguage = language }
        UserDefaults.standard.set(language.rawValue, forKey: defaultsKey)
        let url = CompanionAppGroup.sharedDirectoryURL().appendingPathComponent(sharedFileName)
        try? Data(language.rawValue.utf8).write(to: url, options: [.atomic])
    }

    /// 每次扩展进程被唤醒时重新从 App Group 读取，确保与主 App 刚切换的语言保持一致。
    public static func reloadFromStorage() -> CompanionLanguage {
        let loaded = loadFromStorage()
        lock.withLock { cachedLanguage = loaded }
        return loaded
    }

    private static func loadFromStorage() -> CompanionLanguage {
        let url = CompanionAppGroup.sharedDirectoryURL().appendingPathComponent(sharedFileName)
        if let data = try? Data(contentsOf: url),
           let raw = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
           let lang = CompanionLanguage(rawValue: raw)
        {
            return lang
        }
        if let raw = UserDefaults.standard.string(forKey: defaultsKey),
           let lang = CompanionLanguage(rawValue: raw)
        {
            return lang
        }
        return .system
    }
}

/// 统一三语（English / 简体中文 / 日本語）本地化引擎，遵循极简自然口吻并与 CCCC Web 术语对齐。
public enum L10n {
    public static func t(
        _ key: String,
        language: CompanionLanguage? = nil
    ) -> String {
        let resolved = (language ?? CompanionLanguagePreference.current()).resolved
        return table(for: resolved)[key] ?? en[key] ?? key
    }

    public static func f(
        _ key: String,
        _ args: any CVarArg...,
        language: CompanionLanguage? = nil
    ) -> String {
        let resolved = (language ?? CompanionLanguagePreference.current()).resolved
        let format = table(for: resolved)[key] ?? en[key] ?? key
        return String(format: format, locale: (language ?? CompanionLanguagePreference.current()).locale, arguments: args)
    }

    public static var allKeys: Set<String> {
        Set(en.keys)
    }

    public static func missingKeys(for language: CompanionLanguage.ResolvedLanguage) -> Set<String> {
        let target = table(for: language)
        return allKeys.filter { key in
            guard let value = target[key] else { return true }
            return value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }

    private static func table(for language: CompanionLanguage.ResolvedLanguage) -> [String: String] {
        switch language {
        case .en: return en
        case .zhHans: return zhHans
        case .ja: return ja
        }
    }

    // MARK: - English

    private static let en: [String: String] = [
        // Common
        "common.all": "All",
        "common.all_groups": "All groups",
        "common.cancel": "Cancel",
        "common.close": "Close",
        "common.continue": "Continue",
        "common.done": "Done",
        "common.save": "Save",
        "common.saving": "Saving…",
        "common.search": "Search",
        "common.retry": "Retry",
        "common.drop": "Drop",
        "common.enable": "Enable",
        "common.enabled": "Enabled",
        "common.preview": "Preview",
        "common.now": "Now",
        "common.unavailable": "Unavailable",

        // Language
        "language.title": "Language",
        "language.system": "Follow System",

        // Relative time
        "time.minutes_short": "%dm",
        "time.hours_short": "%dh",
        "time.days_short": "%dd",

        // Needs You kind & buckets
        "kind.approval": "Approval",
        "kind.reply": "Reply",
        "kind.error": "Error",
        "kind.done": "Done",
        "bucket.needs_you": "Needs you",
        "bucket.working": "Working",
        "bucket.settled": "Settled",

        // Scope
        "scope.read": "Read",
        "scope.reply": "Reply",
        "scope.approve": "Approve",

        // Transport & connection
        "transport.direct": "LAN Direct",
        "transport.relay": "Encrypted Relay",
        "transport.offline": "Offline",
        "connection.connected": "Connected",
        "connection.syncing": "Syncing",
        "connection.offline": "Offline",
        "connection.revoked": "Revoked",

        // Inbox
        "inbox.title": "Needs you",
        "inbox.hosts_button": "Hosts",
        "inbox.manage_hosts_a11y": "Manage paired hosts",
        "inbox.scan_qr_a11y": "Scan pairing QR code",
        "inbox.filter_group_a11y": "Filter by group",
        "inbox.empty_no_hosts": "No hosts paired",
        "inbox.empty_pair_action": "Pair a host",
        "inbox.empty_all_clear": "All clear",
        "inbox.empty_no_matches": "No matching items",
        "inbox.connected_to_host": "Connected to %@",
        "inbox.hosts_connected_count": "%d hosts connected",
        "inbox.host_unreachable_single": "%@ unreachable",
        "inbox.hosts_unreachable_count": "%d hosts unreachable",
        "inbox.queued_offline_count": "%d queued offline",
        "inbox.queued_offline_a11y": "Queued offline",
        "inbox.draft_a11y": "Unsent draft",
        "inbox.working_active_count": "%d active",
        "inbox.other_groups": "Other groups",

        // Actions & detail sheet
        "action.approve": "Approve",
        "action.deny": "Deny",
        "action.reply": "Reply",
        "action.send": "Send",
        "action.mark_read": "Mark as read",
        "action.recommended": "Recommended",
        "action.dismiss_request": "Dismiss",
        "action.dismissing_request": "Dismissing…",
        "detail.dismiss_confirm_title": "Dismiss this request?",
        "detail.dismiss_confirm_message": "Marks this question as withdrawn so it leaves Needs you. This cannot be undone.",
        "detail.stale_requester_hint": "Original requester changed or is unavailable. Dismiss this request or send a new message.",
        "detail.recent_context": "Recent group context",
        "detail.no_recent_messages": "No recent messages loaded.",
        "detail.optional_note": "Optional note…",
        "detail.reply_placeholder": "Reply to %@…",
        "detail.reply_a11y_send": "Send reply",
        "detail.dictate_start_a11y": "Dictate reply",
        "detail.dictate_stop_a11y": "Stop dictation",
        "detail.open_chat_a11y": "Open group chat",

        // Group chat
        "chat.groups_section": "Groups",
        "chat.empty_messages": "No messages yet. Send one to start.",
        "chat.message_placeholder": "Message %@…",
        "chat.send_a11y": "Send message",
        "chat.refresh_a11y": "Refresh messages",
        "chat.you": "You",
        "chat.copy_message": "Copy message",
        "chat.copied": "Copied",
        "chat.reply_to_sender": "Message %@",

        // Feedback banners
        "banner.approved": "Approved",
        "banner.denied": "Denied",
        "banner.sent_option": "Sent %@",
        "banner.reply_sent": "Reply sent",
        "banner.request_dismissed": "Request dismissed",
        "banner.message_sent": "Message sent",
        "banner.action_synced": "Action synced",
        "banner.action_rejected": "Action rejected by host",
        "banner.queued_offline": "Queued offline · will sync when reconnected",
        "banner.synced_queued": "Synced %d queued action(s)",
        "banner.queued_attention": "Some queued actions need attention",
        "banner.paired_with": "Paired with %@",
        "banner.disconnected": "Disconnected %@",
        "banner.relay_saved": "Remote relay saved",
        "banner.relay_cleared": "Remote relay cleared",
        "banner.host_renamed": "Renamed to %@",

        // Hosts management
        "hosts.title": "Hosts",
        "hosts.section_paired": "Paired hosts",
        "hosts.pair_first": "Pair your first host",
        "hosts.pair_another_a11y": "Pair another host",
        "hosts.section_offline_queue": "Offline queue",
        "hosts.waiting_connection": "Waiting for host connection",
        "hosts.retry_queued": "Retry queued actions",
        "hosts.section_security": "Device & security",
        "hosts.biometric_lock": "%@ lock",
        "hosts.wake_notifications": "Wake-only notifications",
        "hosts.apns_ready": "APNs ready",
        "hosts.denied_in_settings": "Denied in Settings",
        "hosts.open_settings": "Open Settings",
        "hosts.device_key": "Device key",
        "hosts.device_keys": "Device keys",
        "hosts.per_host_ed25519": "Per-host Ed25519",
        "hosts.device_prefix": "Device · %@",
        "hosts.relay_configured_suffix": "%@ · Relay configured",
        "hosts.remote_relay": "Remote Relay",
        "hosts.rename": "Rename",
        "hosts.rename_title": "Rename host",
        "hosts.rename_placeholder": "Host display name",
        "hosts.retry_connect": "Retry",
        "hosts.re_pair": "Re-pair",
        "hosts.disconnect": "Disconnect",

        // App updates
        "update.section_title": "App & updates",
        "update.current_version": "Version",
        "update.check_now": "Check for updates",
        "update.checking": "Checking…",
        "update.up_to_date": "Up to date",
        "update.banner_available": "Update available · %@",
        "update.available_title": "New version %@",
        "update.action_update": "Update",
        "update.open_testflight": "Open TestFlight",
        "update.dismiss_a11y": "Dismiss update notice",
        "update.check_failed": "Could not check for updates",
        "hosts.last_synced": "Last synced · %@",
        "hosts.last_synced_now": "Synced just now",
        "hosts.status_none": "No hosts paired",
        "hosts.status_connected_relay": "Connected via Encrypted Relay",
        "hosts.status_all_connected": "All %d hosts connected",
        "hosts.status_some_unreachable": "%d of %d hosts unreachable",
        "hosts.disconnect_confirm_title": "Disconnect %@?",
        "hosts.disconnect_confirm_action": "Revoke & disconnect",
        "hosts.disconnect_confirm_message": "Revokes this device token on that host and clears its local queue. Other hosts remain unaffected.",

        // Remote relay sheet
        "relay.title": "Remote Relay",
        "relay.host_label": "Host",
        "relay.status_label": "Status",
        "relay.e2ee_fingerprint": "E2EE Fingerprint",
        "relay.url_placeholder": "https://relay.example.com",
        "relay.token_placeholder": "Relay access token (optional)",
        "relay.footer": "Traffic through the relay is end-to-end encrypted. Leave the address empty to use LAN direct only.",
        "relay.clear_action": "Clear Remote Relay",
        "relay.invalid_scheme": "Enter a valid https:// or wss:// relay address.",
        "relay.invalid_url": "Enter a valid relay address.",

        // Pairing
        "pairing.title": "Pair host",
        "pairing.rescan": "Rescan",
        "pairing.camera_unavailable": "Camera unavailable",
        "pairing.camera_denied": "Camera access is off",
        "pairing.enable_camera": "Allow Camera",
        "pairing.open_settings": "Open Settings",
        "pairing.paste_heading": "Or paste pairing payload",
        "pairing.paste_placeholder": "Paste QR JSON or cccc://pair link",
        "pairing.clipboard_empty": "Clipboard is empty.",
        "pairing.host_id": "Host ID",
        "pairing.host_key": "Host Key",
        "pairing.device_key": "Device Key",
        "pairing.per_host_generated": "Generated per host (Ed25519)",
        "pairing.scopes": "Scopes",
        "pairing.host_address": "Host address",
        "pairing.lan_address_optional": "LAN address (optional)",
        "pairing.lan_address_placeholder": "http://192.168.1.24:8848",
        "pairing.relay_only_placeholder": "Leave blank to pair over Encrypted Relay",
        "pairing.relay_token_label": "Relay access token (optional)",
        "pairing.relay_token_placeholder": "Optional relay passphrase",
        "pairing.host_name": "Host name",
        "pairing.host_name_placeholder": "Mac Studio",
        "pairing.this_device": "This device",
        "pairing.this_device_placeholder": "iPhone",
        "pairing.submit": "Pair with Ed25519 key",
        "pairing.submitting": "Pairing…",
        "pairing.invalid_address": "Enter a valid http:// or https:// host address.",

        // Biometrics & speech
        "biometric.locked_title": "CCCC Locked",
        "biometric.unlock_with": "Unlock with %@",
        "biometric.passcode": "Passcode",
        "biometric.reason": "Unlock CCCC Companion to review and approve host requests.",
        "speech.permission_required": "Speech recognition permission is required.",
        "speech.mic_required": "Microphone permission is required.",
        "speech.unavailable": "Speech recognizer is currently unavailable.",
        "speech.ios_only": "Voice dictation is available on iOS devices.",

        // Notifications & Widgets
        "notify.fallback_approval": "An agent is waiting for your approval.",
        "notify.fallback_reply": "An agent is waiting for your reply.",
        "notify.fallback_error": "A member reported an error.",
        "notify.fallback_done": "New completed work is ready to review.",
        "notify.reply_placeholder": "Reply to agent…",
        "widget.description": "Cross-host waiting count and top pending actions.",
        "widget.waiting_compact": "CCCC · %d waiting",
        "widget.waiting_count": "%d waiting",
        "widget.waiting_label": "waiting",
        "widget.approval_count": "%d approval",
        "widget.reply_count": "%d reply",
        "widget.error_count": "%d error",
        "widget.all_clear_hosts": "All clear across hosts",
        "widget.no_pending_hosts": "No pending items across hosts",

        // Errors
        "error.host_unreachable": "Host unreachable: %@",
        "error.unauthorized_revoked": "Device access was revoked on this host.",
        "error.insufficient_scope": "This device does not have '%@' permission on this host.",
        "error.invalid_pairing": "Invalid pairing code: %@",
        "error.pairing_expired": "This pairing code has expired. Generate a new QR code on your host.",
        "error.invalid_response": "Unexpected host response: %@",
        "error.missing_credential": "Missing device credential in Keychain. Pair this host again.",
        "error.conflict": "Action conflict: %@",
        "error.host_mismatch": "A different host answered at this address.",
        "error.secure_storage": "Secure storage unavailable: %@",
        "error.offline_cached": "Offline · showing cached snapshot",
        "error.host_not_in_core": "Host is not paired on this device.",
        "error.requester_unknown": "Cannot verify the original requester. Dismiss this request or send a new message.",
        "error.requester_unavailable": "The member who asked is no longer available. Dismiss this request.",
        "error.reply_request_closed": "This request has already been answered or closed.",
        "error.unsupported_request_source": "This request came from another group. Reply in group chat instead.",
        "error.question_unavailable": "Cannot load options for this question. Send a text reply instead.",
        "error.attachments_unsupported": "This member accepts text replies only.",
        "error.scope_denied": "This host version or device scope does not allow this action yet.",
        "error.dismiss_requires_update": "Update the app and host to dismiss from iPhone, or dismiss on desktop.",
        "error.dismiss_host_outdated": "This host does not support dismissing from iPhone yet. Update the host or dismiss on desktop.",
    ]

    // MARK: - 简体中文

    private static let zhHans: [String: String] = [
        // Common
        "common.all": "全部",
        "common.all_groups": "全部群组",
        "common.cancel": "取消",
        "common.close": "关闭",
        "common.continue": "继续",
        "common.done": "完成",
        "common.save": "保存",
        "common.saving": "保存中…",
        "common.search": "搜索",
        "common.retry": "重试",
        "common.drop": "移除",
        "common.enable": "开启",
        "common.enabled": "已开启",
        "common.preview": "示例",
        "common.now": "刚刚",
        "common.unavailable": "不可用",

        // Language
        "language.title": "语言",
        "language.system": "跟随系统",

        // Relative time
        "time.minutes_short": "%d分钟",
        "time.hours_short": "%d小时",
        "time.days_short": "%d天",

        // Needs You kind & buckets
        "kind.approval": "待审批",
        "kind.reply": "待回复",
        "kind.error": "异常",
        "kind.done": "已完成",
        "bucket.needs_you": "待你处理",
        "bucket.working": "进行中",
        "bucket.settled": "已处理",

        // Scope
        "scope.read": "只读",
        "scope.reply": "回复",
        "scope.approve": "审批",

        // Transport & connection
        "transport.direct": "局域网直连",
        "transport.relay": "加密中转",
        "transport.offline": "离线",
        "connection.connected": "已连接",
        "connection.syncing": "同步中",
        "connection.offline": "离线",
        "connection.revoked": "已撤销",

        // Inbox
        "inbox.title": "待你处理",
        "inbox.hosts_button": "主机",
        "inbox.manage_hosts_a11y": "管理已配对主机",
        "inbox.scan_qr_a11y": "扫描配对二维码",
        "inbox.filter_group_a11y": "按群组筛选",
        "inbox.empty_no_hosts": "尚未配对主机",
        "inbox.empty_pair_action": "配对主机",
        "inbox.empty_all_clear": "暂无待处理事项",
        "inbox.empty_no_matches": "没有匹配的结果",
        "inbox.connected_to_host": "已连接 %@",
        "inbox.hosts_connected_count": "已连接 %d 台主机",
        "inbox.host_unreachable_single": "%@ 暂时无法连接",
        "inbox.hosts_unreachable_count": "%d 台主机暂时无法连接",
        "inbox.queued_offline_count": "%d 项离线待同步",
        "inbox.queued_offline_a11y": "离线排队中",
        "inbox.draft_a11y": "有未发送草稿",
        "inbox.working_active_count": "%d 个运行中",
        "inbox.other_groups": "其他工作组",

        // Actions & detail sheet
        "action.approve": "允许",
        "action.deny": "拒绝",
        "action.reply": "回复",
        "action.send": "发送",
        "action.mark_read": "标记已读",
        "action.recommended": "推荐",
        "action.dismiss_request": "废弃",
        "action.dismissing_request": "正在废弃…",
        "detail.dismiss_confirm_title": "废弃这条请求？",
        "detail.dismiss_confirm_message": "将这个问题标为已撤回并移出待处理列表，无法撤销。",
        "detail.stale_requester_hint": "原提问成员已变更，无法直接答复。可废弃此请求或在群聊发送新消息。",
        "detail.recent_context": "最近群聊上下文",
        "detail.no_recent_messages": "暂无最近消息。",
        "detail.optional_note": "补充说明（可选）…",
        "detail.reply_placeholder": "回复 %@…",
        "detail.reply_a11y_send": "发送回复",
        "detail.dictate_start_a11y": "语音输入",
        "detail.dictate_stop_a11y": "停止录音",
        "detail.open_chat_a11y": "打开群聊",

        // Group chat
        "chat.groups_section": "工作组",
        "chat.empty_messages": "暂无消息，发一条开始对话。",
        "chat.message_placeholder": "发给 %@…",
        "chat.send_a11y": "发送消息",
        "chat.refresh_a11y": "刷新消息",
        "chat.you": "我",
        "chat.copy_message": "复制消息",
        "chat.copied": "已复制",
        "chat.reply_to_sender": "发给 %@",

        // Feedback banners
        "banner.approved": "已允许",
        "banner.denied": "已拒绝",
        "banner.sent_option": "已发送：%@",
        "banner.reply_sent": "已发送回复",
        "banner.request_dismissed": "已废弃该请求",
        "banner.message_sent": "消息已发送",
        "banner.action_synced": "操作已同步",
        "banner.action_rejected": "主机拒绝了此操作",
        "banner.queued_offline": "已离线排队，重连后自动同步",
        "banner.synced_queued": "已同步 %d 项离线操作",
        "banner.queued_attention": "部分离线操作需要处理",
        "banner.paired_with": "已配对 %@",
        "banner.disconnected": "已断开 %@",
        "banner.relay_saved": "远端中转已保存",
        "banner.relay_cleared": "已清空远端中转",
        "banner.host_renamed": "已重命名为 %@",

        // Hosts management
        "hosts.title": "主机",
        "hosts.section_paired": "已配对主机",
        "hosts.pair_first": "配对第一台主机",
        "hosts.pair_another_a11y": "配对新主机",
        "hosts.section_offline_queue": "离线队列",
        "hosts.waiting_connection": "等待主机重连",
        "hosts.retry_queued": "立即重试排队操作",
        "hosts.section_security": "设备与安全",
        "hosts.biometric_lock": "%@ 锁定",
        "hosts.wake_notifications": "静默唤醒通知",
        "hosts.apns_ready": "APNs 已就绪",
        "hosts.denied_in_settings": "已在系统设置中关闭",
        "hosts.open_settings": "前往设置",
        "hosts.device_key": "设备密钥",
        "hosts.device_keys": "设备密钥",
        "hosts.per_host_ed25519": "每台主机独立 Ed25519",
        "hosts.device_prefix": "设备 · %@",
        "hosts.relay_configured_suffix": "%@ · 已配中转",
        "hosts.remote_relay": "远端中转",
        "hosts.rename": "重命名",
        "hosts.rename_title": "重命名主机",
        "hosts.rename_placeholder": "主机显示名称",
        "hosts.retry_connect": "重试",
        "hosts.re_pair": "重新配对",
        "hosts.disconnect": "断开",

        // App updates
        "update.section_title": "应用与更新",
        "update.current_version": "当前版本",
        "update.check_now": "检查更新",
        "update.checking": "检查中…",
        "update.up_to_date": "已是最新版本",
        "update.banner_available": "发现新版本 %@",
        "update.available_title": "可更新至 %@",
        "update.action_update": "更新",
        "update.open_testflight": "打开 TestFlight",
        "update.dismiss_a11y": "忽略更新提示",
        "update.check_failed": "检查更新失败，请稍后重试",
        "hosts.last_synced": "上次同步 · %@",
        "hosts.last_synced_now": "刚刚同步",
        "hosts.status_none": "尚未配对主机",
        "hosts.status_connected_relay": "已通过加密中转连接",
        "hosts.status_all_connected": "全部 %d 台主机已连接",
        "hosts.status_some_unreachable": "%d / %d 台主机无法连接",
        "hosts.disconnect_confirm_title": "断开 %@？",
        "hosts.disconnect_confirm_action": "撤销并断开",
        "hosts.disconnect_confirm_message": "将在该主机撤销当前设备授权并清空其本地队列，不影响其他主机。",

        // Remote relay sheet
        "relay.title": "远端中转",
        "relay.host_label": "主机",
        "relay.status_label": "当前状态",
        "relay.e2ee_fingerprint": "端到端加密指纹",
        "relay.url_placeholder": "https://relay.example.com",
        "relay.token_placeholder": "中转访问口令（可选）",
        "relay.footer": "经由中转的流量全程端到端加密。留空中转地址则仅使用局域网直连。",
        "relay.clear_action": "清空远端中转",
        "relay.invalid_scheme": "请输入有效的 https:// 或 wss:// 中转地址。",
        "relay.invalid_url": "请输入有效的中转地址。",

        // Pairing
        "pairing.title": "配对主机",
        "pairing.rescan": "重扫",
        "pairing.camera_unavailable": "相机不可用",
        "pairing.camera_denied": "相机权限未开启",
        "pairing.enable_camera": "开启相机扫码",
        "pairing.open_settings": "前往设置",
        "pairing.paste_heading": "或粘贴配对内容",
        "pairing.paste_placeholder": "粘贴二维码 JSON 或 cccc://pair 链接",
        "pairing.clipboard_empty": "剪贴板为空。",
        "pairing.host_id": "主机 ID",
        "pairing.host_key": "主机公钥",
        "pairing.device_key": "设备密钥",
        "pairing.per_host_generated": "配对时自动生成独立密钥 (Ed25519)",
        "pairing.scopes": "权限",
        "pairing.host_address": "主机地址",
        "pairing.lan_address_optional": "局域网地址（可选）",
        "pairing.lan_address_placeholder": "http://192.168.1.24:8848",
        "pairing.relay_only_placeholder": "留空则直接通过加密中转配对",
        "pairing.relay_token_label": "中转访问口令（可选）",
        "pairing.relay_token_placeholder": "如中转服务设了口令请填写",
        "pairing.host_name": "主机名称",
        "pairing.host_name_placeholder": "Mac Studio",
        "pairing.this_device": "本机名称",
        "pairing.this_device_placeholder": "iPhone",
        "pairing.submit": "使用 Ed25519 密钥配对",
        "pairing.submitting": "配对中…",
        "pairing.invalid_address": "请输入有效的 http:// 或 https:// 主机地址。",

        // Biometrics & speech
        "biometric.locked_title": "CCCC 已锁定",
        "biometric.unlock_with": "使用 %@ 解锁",
        "biometric.passcode": "密码",
        "biometric.reason": "解锁 CCCC 以查看并处理主机请求。",
        "speech.permission_required": "需要开启语音识别权限。",
        "speech.mic_required": "需要开启麦克风权限。",
        "speech.unavailable": "语音识别当前不可用。",
        "speech.ios_only": "语音输入仅在 iOS 设备可用。",

        // Notifications & Widgets
        "notify.fallback_approval": "有成员正在等待你的审批。",
        "notify.fallback_reply": "有成员正在等待你的回复。",
        "notify.fallback_error": "有成员报告了运行异常。",
        "notify.fallback_done": "有已完成的工作等你查看。",
        "notify.reply_placeholder": "回复成员…",
        "widget.description": "跨主机待处理数量与重点提醒。",
        "widget.waiting_compact": "CCCC · %d 项待处理",
        "widget.waiting_count": "%d 项待处理",
        "widget.waiting_label": "待处理",
        "widget.approval_count": "%d 审批",
        "widget.reply_count": "%d 回复",
        "widget.error_count": "%d 异常",
        "widget.all_clear_hosts": "全部主机暂无待办",
        "widget.no_pending_hosts": "当前没有待处理事项",

        // Errors
        "error.host_unreachable": "无法连接主机：%@",
        "error.unauthorized_revoked": "此设备在该主机的授权已被撤销。",
        "error.insufficient_scope": "此设备在该主机没有「%@」权限。",
        "error.invalid_pairing": "配对码无效：%@",
        "error.pairing_expired": "配对码已过期，请在主机上重新生成二维码。",
        "error.invalid_response": "主机返回数据异常：%@",
        "error.missing_credential": "钥匙串中缺少设备凭据，请重新配对此主机。",
        "error.conflict": "操作冲突：%@",
        "error.host_mismatch": "该地址响应的主机身份与记录不符。",
        "error.secure_storage": "安全存储不可用：%@",
        "error.offline_cached": "离线 · 正在显示缓存数据",
        "error.host_not_in_core": "此主机尚未在本机配对。",
        "error.requester_unknown": "无法确认原提问成员，请废弃此请求或在群聊发送新消息。",
        "error.requester_unavailable": "原提问成员已离开或被替换，请废弃此请求。",
        "error.reply_request_closed": "这条请求已答复或已关闭。",
        "error.unsupported_request_source": "这条请求来自其他工作组，请在群聊中直接回复。",
        "error.question_unavailable": "无法读取该问题的选项，请直接输入文字回复。",
        "error.attachments_unsupported": "该成员仅支持文字回复。",
        "error.scope_denied": "当前设备权限或主机版本暂不支持此操作。",
        "error.dismiss_requires_update": "请更新客户端与主机以在手机端废弃，也可先在电脑端废弃。",
        "error.dismiss_host_outdated": "当前主机版本暂不支持从手机废弃，请更新主机或在电脑端废弃。",
    ]

    // MARK: - 日本語

    private static let ja: [String: String] = [
        // Common
        "common.all": "すべて",
        "common.all_groups": "すべてのグループ",
        "common.cancel": "キャンセル",
        "common.close": "閉じる",
        "common.continue": "続行",
        "common.done": "完了",
        "common.save": "保存",
        "common.saving": "保存中…",
        "common.search": "検索",
        "common.retry": "再試行",
        "common.drop": "削除",
        "common.enable": "有効化",
        "common.enabled": "有効",
        "common.preview": "プレビュー",
        "common.now": "たった今",
        "common.unavailable": "利用不可",

        // Language
        "language.title": "言語",
        "language.system": "システムに従う",

        // Relative time
        "time.minutes_short": "%d分",
        "time.hours_short": "%d時間",
        "time.days_short": "%d日",

        // Needs You kind & buckets
        "kind.approval": "承認待ち",
        "kind.reply": "返信待ち",
        "kind.error": "異常",
        "kind.done": "完了",
        "bucket.needs_you": "要対応",
        "bucket.working": "進行中",
        "bucket.settled": "対応済み",

        // Scope
        "scope.read": "閲覧",
        "scope.reply": "返信",
        "scope.approve": "承認",

        // Transport & connection
        "transport.direct": "LAN 直接接続",
        "transport.relay": "暗号化リレー",
        "transport.offline": "オフライン",
        "connection.connected": "接続済み",
        "connection.syncing": "同期中",
        "connection.offline": "オフライン",
        "connection.revoked": "失効済み",

        // Inbox
        "inbox.title": "要対応",
        "inbox.hosts_button": "ホスト",
        "inbox.manage_hosts_a11y": "ペアリング済みホストを管理",
        "inbox.scan_qr_a11y": "ペアリング QR コードをスキャン",
        "inbox.filter_group_a11y": "グループで絞り込み",
        "inbox.empty_no_hosts": "ホストが未接続です",
        "inbox.empty_pair_action": "ホストを追加",
        "inbox.empty_all_clear": "対応待ちはありません",
        "inbox.empty_no_matches": "一致する項目がありません",
        "inbox.connected_to_host": "%@ に接続中",
        "inbox.hosts_connected_count": "%d 台のホストに接続中",
        "inbox.host_unreachable_single": "%@ に接続できません",
        "inbox.hosts_unreachable_count": "%d 台のホストに接続できません",
        "inbox.queued_offline_count": "オフライン保留 %d 件",
        "inbox.queued_offline_a11y": "オフライン保留中",
        "inbox.draft_a11y": "未送信の下書き",
        "inbox.working_active_count": "%d 件稼働中",
        "inbox.other_groups": "その他のグループ",

        // Actions & detail sheet
        "action.approve": "許可",
        "action.deny": "拒否",
        "action.reply": "返信",
        "action.send": "送信",
        "action.mark_read": "既読にする",
        "action.recommended": "推奨",
        "action.dismiss_request": "取り下げる",
        "action.dismissing_request": "取り下げ中…",
        "detail.dismiss_confirm_title": "この依頼を取り下げますか？",
        "detail.dismiss_confirm_message": "この質問を取り下げ済みにして要対応から外します。元に戻せません。",
        "detail.stale_requester_hint": "元の依頼者が変更されたため直接返信できません。取り下げるかチャットで新しく送信してください。",
        "detail.recent_context": "最近のグループ履歴",
        "detail.no_recent_messages": "最近のメッセージはありません。",
        "detail.optional_note": "メモ（任意）…",
        "detail.reply_placeholder": "%@ に返信…",
        "detail.reply_a11y_send": "返信を送信",
        "detail.dictate_start_a11y": "音声入力",
        "detail.dictate_stop_a11y": "音声入力を停止",
        "detail.open_chat_a11y": "グループチャットを開く",

        // Group chat
        "chat.groups_section": "グループ",
        "chat.empty_messages": "メッセージはまだありません。送信して開始できます。",
        "chat.message_placeholder": "%@ に送信…",
        "chat.send_a11y": "メッセージを送信",
        "chat.refresh_a11y": "メッセージを更新",
        "chat.you": "自分",
        "chat.copy_message": "メッセージをコピー",
        "chat.copied": "コピーしました",
        "chat.reply_to_sender": "%@ に送信",

        // Feedback banners
        "banner.approved": "許可しました",
        "banner.denied": "拒否しました",
        "banner.sent_option": "送信しました：%@",
        "banner.reply_sent": "返信を送信しました",
        "banner.request_dismissed": "依頼を取り下げました",
        "banner.message_sent": "メッセージを送信しました",
        "banner.action_synced": "操作を同期しました",
        "banner.action_rejected": "ホストにより拒否されました",
        "banner.queued_offline": "オフライン保存済み・再接続後に自動送信します",
        "banner.synced_queued": "保留中の操作を %d 件同期しました",
        "banner.queued_attention": "確認が必要な保留操作があります",
        "banner.paired_with": "%@ とペアリングしました",
        "banner.disconnected": "%@ を切断しました",
        "banner.relay_saved": "リモートリレーを保存しました",
        "banner.relay_cleared": "リモートリレーを解除しました",
        "banner.host_renamed": "%@ に名前を変更しました",

        // Hosts management
        "hosts.title": "ホスト",
        "hosts.section_paired": "ペアリング済みホスト",
        "hosts.pair_first": "最初のホストを追加",
        "hosts.pair_another_a11y": "別のホストを追加",
        "hosts.section_offline_queue": "オフラインキュー",
        "hosts.waiting_connection": "ホストへの再接続待ち",
        "hosts.retry_queued": "保留中の操作を再試行",
        "hosts.section_security": "デバイスとセキュリティ",
        "hosts.biometric_lock": "%@ ロック",
        "hosts.wake_notifications": "ウェイク通知",
        "hosts.apns_ready": "APNs 準備完了",
        "hosts.denied_in_settings": "設定で無効",
        "hosts.open_settings": "設定を開く",
        "hosts.device_key": "デバイス鍵",
        "hosts.device_keys": "デバイス鍵",
        "hosts.per_host_ed25519": "ホストごとに独立 Ed25519",
        "hosts.device_prefix": "デバイス · %@",
        "hosts.relay_configured_suffix": "%@ · リレー設定済み",
        "hosts.remote_relay": "リモートリレー",
        "hosts.rename": "名前を変更",
        "hosts.rename_title": "ホスト名を変更",
        "hosts.rename_placeholder": "ホスト表示名",
        "hosts.retry_connect": "再試行",
        "hosts.re_pair": "再ペアリング",
        "hosts.disconnect": "切断",

        // App updates
        "update.section_title": "アプリとアップデート",
        "update.current_version": "現在のバージョン",
        "update.check_now": "アップデートを確認",
        "update.checking": "確認中…",
        "update.up_to_date": "最新バージョンです",
        "update.banner_available": "新しいバージョン %@ があります",
        "update.available_title": "%@ へアップデート可能",
        "update.action_update": "更新",
        "update.open_testflight": "TestFlight を開く",
        "update.dismiss_a11y": "アップデート通知を閉じる",
        "update.check_failed": "アップデートの確認に失敗しました",
        "hosts.last_synced": "最終同期 · %@",
        "hosts.last_synced_now": "たった今同期",
        "hosts.status_none": "ホストが未接続です",
        "hosts.status_connected_relay": "暗号化リレーで接続中",
        "hosts.status_all_connected": "全 %d 台のホストに接続中",
        "hosts.status_some_unreachable": "%d / %d 台のホストに接続できません",
        "hosts.disconnect_confirm_title": "%@ を切断しますか？",
        "hosts.disconnect_confirm_action": "失効して切断",
        "hosts.disconnect_confirm_message": "このホスト上のデバイス認証を失効させ、ローカルキューを削除します。他のホストには影響しません。",

        // Remote relay sheet
        "relay.title": "リモートリレー",
        "relay.host_label": "ホスト",
        "relay.status_label": "状態",
        "relay.e2ee_fingerprint": "E2EE フィンガープリント",
        "relay.url_placeholder": "https://relay.example.com",
        "relay.token_placeholder": "リレーアクセストークン（任意）",
        "relay.footer": "リレー経由の通信はエンドツーエンドで暗号化されます。空欄にすると LAN 直接接続のみを使用します。",
        "relay.clear_action": "リモートリレーを解除",
        "relay.invalid_scheme": "有効な https:// または wss:// アドレスを入力してください。",
        "relay.invalid_url": "有効なリレーアドレスを入力してください。",

        // Pairing
        "pairing.title": "ホストを追加",
        "pairing.rescan": "再スキャン",
        "pairing.camera_unavailable": "カメラを利用できません",
        "pairing.camera_denied": "カメラへのアクセスがオフです",
        "pairing.enable_camera": "カメラを許可",
        "pairing.open_settings": "設定を開く",
        "pairing.paste_heading": "またはペアリング情報を貼り付け",
        "pairing.paste_placeholder": "QR の JSON または cccc://pair リンクを貼り付け",
        "pairing.clipboard_empty": "クリップボードが空です。",
        "pairing.host_id": "ホスト ID",
        "pairing.host_key": "ホスト鍵",
        "pairing.device_key": "デバイス鍵",
        "pairing.per_host_generated": "ホストごとに自動生成 (Ed25519)",
        "pairing.scopes": "権限",
        "pairing.host_address": "ホストアドレス",
        "pairing.lan_address_optional": "LAN アドレス（任意）",
        "pairing.lan_address_placeholder": "http://192.168.1.24:8848",
        "pairing.relay_only_placeholder": "空欄で暗号化リレー経由のペアリング",
        "pairing.relay_token_label": "リレーアクセストークン（任意）",
        "pairing.relay_token_placeholder": "リレーパスフレーズ（任意）",
        "pairing.host_name": "ホスト名",
        "pairing.host_name_placeholder": "Mac Studio",
        "pairing.this_device": "このデバイス",
        "pairing.this_device_placeholder": "iPhone",
        "pairing.submit": "Ed25519 鍵でペアリング",
        "pairing.submitting": "ペアリング中…",
        "pairing.invalid_address": "有効な http:// または https:// アドレスを入力してください。",

        // Biometrics & speech
        "biometric.locked_title": "CCCC はロック中です",
        "biometric.unlock_with": "%@ でロック解除",
        "biometric.passcode": "パスコード",
        "biometric.reason": "ホストからの依頼を確認・承認するにはロックを解除してください。",
        "speech.permission_required": "音声認識の権限が必要です。",
        "speech.mic_required": "マイクの権限が必要です。",
        "speech.unavailable": "音声認識は現在利用できません。",
        "speech.ios_only": "音声入力は iOS デバイスでのみ利用できます。",

        // Notifications & Widgets
        "notify.fallback_approval": "エージェントが承認を待っています。",
        "notify.fallback_reply": "エージェントが返信を待っています。",
        "notify.fallback_error": "メンバーから異常が報告されました。",
        "notify.fallback_done": "完了した作業を確認できます。",
        "notify.reply_placeholder": "エージェントへ返信…",
        "widget.description": "複数ホストの要対応件数と最新項目を表示します。",
        "widget.waiting_compact": "CCCC · 要対応 %d 件",
        "widget.waiting_count": "要対応 %d 件",
        "widget.waiting_label": "要対応",
        "widget.approval_count": "承認 %d",
        "widget.reply_count": "返信 %d",
        "widget.error_count": "異常 %d",
        "widget.all_clear_hosts": "全ホスト対応待ちなし",
        "widget.no_pending_hosts": "対応待ちの項目はありません",

        // Errors
        "error.host_unreachable": "ホストに接続できません：%@",
        "error.unauthorized_revoked": "このホストでのデバイス認証は失効しています。",
        "error.insufficient_scope": "このホストで「%@」権限がありません。",
        "error.invalid_pairing": "無効なペアリングコード：%@",
        "error.pairing_expired": "ペアリングコードの有効期限が切れています。ホスト側で再生成してください。",
        "error.invalid_response": "ホストからの応答が不正です：%@",
        "error.missing_credential": "キーチェーンに認証情報がありません。再度ペアリングしてください。",
        "error.conflict": "操作が競合しました：%@",
        "error.host_mismatch": "このアドレスで別のホストが応答しました。",
        "error.secure_storage": "セキュアストレージを利用できません：%@",
        "error.offline_cached": "オフライン · キャッシュを表示中",
        "error.host_not_in_core": "このホストは未ペアリングです。",
        "error.requester_unknown": "元の依頼者を確認できません。この依頼を取り下げるか新しいメッセージを送ってください。",
        "error.requester_unavailable": "元の依頼者は退出または変更されました。この依頼を取り下げてください。",
        "error.reply_request_closed": "この依頼はすでに回答または終了されています。",
        "error.unsupported_request_source": "別のグループからの依頼です。グループチャットで返信してください。",
        "error.question_unavailable": "選択肢を読み込めませんでした。テキストで返信してください。",
        "error.attachments_unsupported": "このメンバーはテキスト返信のみ対応しています。",
        "error.scope_denied": "この操作は現在のホストまたはデバイス権限で許可されていません。",
        "error.dismiss_requires_update": "iPhone から取り下げるにはアプリとホストを更新するか、PC 側で取り下げてください。",
        "error.dismiss_host_outdated": "このホストは iPhone からの取り下げに未対応です。ホストを更新するか PC 側で取り下げてください。",
    ]
}
