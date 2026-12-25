import CCCCCompanionCore
import CCCCCompanionUI
import SwiftUI
import UIKit

/// 主 App 生命周期代理：承接 APNs deviceToken 上报与静默 wake-only 推送唤醒。
@MainActor
final class CompanionAppDelegate: NSObject, UIApplicationDelegate {
    let pushManager = WakePushManager()

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        true
    }

    func application(
        _ application: UIApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
    ) {
        pushManager.didRegisterAPNsToken(deviceToken)
    }

    func application(
        _ application: UIApplication,
        didFailToRegisterForRemoteNotificationsWithError error: any Error
    ) {
        // Simulator 或未配置签名的环境静默忽略，不干扰正常 LAN 使用
    }

    func application(
        _ application: UIApplication,
        didReceiveRemoteNotification userInfo: [AnyHashable: Any]
    ) async -> UIBackgroundFetchResult {
        let handled = await pushManager.handleRemoteWake(userInfo: userInfo)
        return handled ? .newData : .noData
    }
}

@main
struct CCCCCompanionApp: App {
    @UIApplicationDelegateAdaptor(CompanionAppDelegate.self) private var appDelegate
    @State private var store = CompanionStore()

    var body: some Scene {
        WindowGroup {
            CompanionRootView(store: store, pushManager: appDelegate.pushManager)
        }
    }
}
