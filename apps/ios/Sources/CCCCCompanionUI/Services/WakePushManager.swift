import CCCCCompanionCore
import Foundation
import Observation
import UserNotifications

#if os(iOS)
import UIKit
#endif

/// 点击系统通知横幅进入 App 时的目标定位信息。
public struct NotificationRouteTarget: Sendable, Equatable, Identifiable {
    public let id: String
    public let hostId: String
    public let groupId: String
    public let itemId: String?

    public init(hostId: String, groupId: String, itemId: String?) {
        self.id = "\(hostId)::\(groupId)::\(itemId ?? UUID().uuidString)"
        self.hostId = hostId
        self.groupId = groupId
        self.itemId = itemId
    }
}

/// APNs wake-only 与原生交互式通知管理器：
/// - 注册交互式通知类别：`NEEDS_YOU_APPROVAL`（Approve/Deny）与 `NEEDS_YOU_REPLY`（通知栏文本快捷回复）；
/// - 接收 APNs `deviceToken` 并通过 `CompanionStore` 上报至各已配对 Host（绝不上传消息正文）；
/// - 收到 wake-only 静默/远端通知后唤醒拉取对应 Host 摘要，必要时投递本地富通知；
/// - 持续同步系统 App 角标（`setBadgeCount` = 跨 Host `needs-you` 总数）。
@MainActor
@Observable
public final class WakePushManager: NSObject {
    public private(set) var authorizationStatus: UNAuthorizationStatus = .notDetermined
    public private(set) var apnsHexToken: String?
    public private(set) var lastWakeReceivedAt: Date?
    public private(set) var pendingRouteTarget: NotificationRouteTarget?

    @ObservationIgnored public weak var store: CompanionStore?

    public func consumePendingRouteTarget() -> NotificationRouteTarget? {
        let target = pendingRouteTarget
        pendingRouteTarget = nil
        return target
    }

    public override init() {
        super.init()
    }

    public func configure(store: CompanionStore) {
        self.store = store
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        registerInteractiveCategories(on: center)
        Task {
            await refreshAuthorizationStatus()
        }
    }

    /// 语言切换后刷新系统交互式通知按钮文案。
    public func refreshInteractiveCategories() {
        registerInteractiveCategories(on: UNUserNotificationCenter.current())
    }

    /// 注册交互式通知类别（锁屏/下拉通知直接一键 Approve/Deny 或输入文字回复）。
    public func registerInteractiveCategories(on center: UNUserNotificationCenter) {
        let approveAction = UNNotificationAction(
            identifier: CompanionNotificationIdentifiers.approveAction,
            title: L10n.t("action.approve"),
            options: []
        )
        let denyAction = UNNotificationAction(
            identifier: CompanionNotificationIdentifiers.denyAction,
            title: L10n.t("action.deny"),
            options: [.destructive]
        )
        let approvalCategory = UNNotificationCategory(
            identifier: CompanionNotificationIdentifiers.approvalCategory,
            actions: [approveAction, denyAction],
            intentIdentifiers: [],
            options: [.customDismissAction]
        )

        let quickReplyAction = UNTextInputNotificationAction(
            identifier: CompanionNotificationIdentifiers.quickReplyAction,
            title: L10n.t("action.reply"),
            options: [],
            textInputButtonTitle: L10n.t("action.send"),
            textInputPlaceholder: L10n.t("notify.reply_placeholder")
        )
        let replyCategory = UNNotificationCategory(
            identifier: CompanionNotificationIdentifiers.replyCategory,
            actions: [quickReplyAction],
            intentIdentifiers: [],
            options: [.customDismissAction]
        )

        let infoCategory = UNNotificationCategory(
            identifier: CompanionNotificationIdentifiers.infoCategory,
            actions: [],
            intentIdentifiers: [],
            options: []
        )

        center.setNotificationCategories([approvalCategory, replyCategory, infoCategory])
    }

    public func requestPermissionAndRegister() async {
        let center = UNUserNotificationCenter.current()
        do {
            let granted = try await center.requestAuthorization(options: [.alert, .sound, .badge])
            await refreshAuthorizationStatus()
            #if os(iOS)
            if granted {
                UIApplication.shared.registerForRemoteNotifications()
            }
            #else
            _ = granted
            #endif
        } catch {
            await refreshAuthorizationStatus()
        }
    }

    public func refreshAuthorizationStatus() async {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        authorizationStatus = settings.authorizationStatus
    }

    /// 由 `UIApplicationDelegate.didRegisterForRemoteNotificationsWithDeviceToken` 调用。
    public func didRegisterAPNsToken(_ tokenData: Data) {
        let hex = tokenData.map { String(format: "%02x", $0) }.joined()
        apnsHexToken = hex
        let isSandbox = Self.currentAPNsSandboxFlag
        Task {
            await store?.registerAPNsTokenAcrossHosts(hex, sandbox: isSandbox)
        }
    }

    /// 新配对 Host 成功后，若本机已持有 APNs token，立即向该 Host 补报推送凭据。
    public func registerTokenForHost(_ host: HostRecord) {
        guard let hex = apnsHexToken, !hex.isEmpty else { return }
        let isSandbox = Self.currentAPNsSandboxFlag
        Task {
            await store?.registerAPNsToken(hex, for: host, sandbox: isSandbox)
        }
    }

    private static var currentAPNsSandboxFlag: Bool {
        #if DEBUG
        return true
        #else
        return false
        #endif
    }

    /// 处理 APNs 静默/远端 wake-only 推送（仅含 `host_id` + `event_kind`，绝不含正文）。
    public func handleRemoteWake(userInfo: [AnyHashable: Any]) async -> Bool {
        guard let payload = Self.parseWakePayload(from: userInfo) else {
            return false
        }
        lastWakeReceivedAt = Date()
        await store?.handleWakeNotification(payload: payload)
        return true
    }

    /// 同步系统桌面图标角标与跨 Host `needs-you` 计数一致。
    public func syncBadge(count: Int) {
        let safeCount = max(0, count)
        Task {
            try? await UNUserNotificationCenter.current().setBadgeCount(safeCount)
        }
    }

    /// 前台/轮询发现新增 `needs-you` 条目时投递原生本地通知（支持交互动作）。
    public func postLocalNotification(for row: InboxRowModel, badgeCount: Int) {
        guard authorizationStatus == .authorized || authorizationStatus == .provisional else {
            return
        }
        let enriched = WakeNotificationEnricher.buildPayload(
            item: row.item,
            hostName: row.hostName,
            groupTitle: row.groupTitle,
            badgeCount: badgeCount
        )
        let content = UNMutableNotificationContent()
        content.title = enriched.title
        content.subtitle = enriched.subtitle
        content.body = enriched.body
        content.categoryIdentifier = enriched.categoryIdentifier
        content.threadIdentifier = enriched.threadIdentifier
        content.badge = NSNumber(value: enriched.badgeCount)
        content.sound = .default
        content.userInfo = enriched.userInfo

        let request = UNNotificationRequest(
            identifier: "cccc.needsyou.\(row.id)",
            content: content,
            trigger: nil
        )
        UNUserNotificationCenter.current().add(request)
    }

    public static func parseWakePayload(from userInfo: [AnyHashable: Any]) -> PushWakePayload? {
        if let ccccDict = userInfo["cccc"] as? [String: Any],
           let hostId = ccccDict["host_id"] as? String,
           let kindRaw = ccccDict["event_kind"] as? String,
           let kind = NeedsYouKind(rawValue: kindRaw)
        {
            return PushWakePayload(hostId: hostId, eventKind: kind)
        }
        if let hostId = userInfo["host_id"] as? String,
           let kindRaw = userInfo["event_kind"] as? String,
           let kind = NeedsYouKind(rawValue: kindRaw)
        {
            return PushWakePayload(hostId: hostId, eventKind: kind)
        }
        return nil
    }
}

extension WakePushManager: UNUserNotificationCenterDelegate {
    nonisolated public func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .sound, .badge, .list]
    }

    @MainActor
    private func processNotificationResponse(
        actionId: String,
        payload: [String: String],
        replyText: String?
    ) async {
        if actionId == UNNotificationDefaultActionIdentifier,
           let hostId = payload[CompanionNotificationIdentifiers.userInfoHostId],
           let groupId = payload[CompanionNotificationIdentifiers.userInfoGroupId]
        {
            pendingRouteTarget = NotificationRouteTarget(
                hostId: hostId,
                groupId: groupId,
                itemId: payload[CompanionNotificationIdentifiers.userInfoItemId]
            )
            return
        }
        guard let store else { return }
        await store.ensureBootstrapped()
        await store.handleNotificationAction(
            actionIdentifier: actionId,
            userInfo: payload,
            replyText: replyText
        )
    }

    nonisolated public func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        let actionId = response.actionIdentifier
        let rawUserInfo = response.notification.request.content.userInfo
        var stringUserInfo: [String: String] = [:]
        for (key, value) in rawUserInfo {
            if let k = key as? String, let v = value as? String {
                stringUserInfo[k] = v
            }
        }
        let replyText = (response as? UNTextInputNotificationResponse)?.userText

        // 严格等待后台初始化与动作同步/入队完成后再返回，防止 iOS 提前挂起进程丢弃审批或回复。
        await processNotificationResponse(
            actionId: actionId,
            payload: stringUserInfo,
            replyText: replyText
        )
    }
}
