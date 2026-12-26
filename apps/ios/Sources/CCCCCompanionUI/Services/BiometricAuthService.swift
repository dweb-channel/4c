import CCCCCompanionCore
import Foundation
import LocalAuthentication
import Observation

/// Face ID / Touch ID 生物识别锁服务。
@MainActor
@Observable
public final class BiometricAuthService {
    private static let enabledKey = "cccc.companion.biometric_lock.enabled"

    public var isLockEnabled: Bool {
        didSet {
            UserDefaults.standard.set(isLockEnabled, forKey: Self.enabledKey)
            if !isLockEnabled {
                isUnlocked = true
            }
        }
    }

    public private(set) var isUnlocked: Bool
    public private(set) var lastError: String?

    public init() {
        let enabled = UserDefaults.standard.bool(forKey: Self.enabledKey)
        self.isLockEnabled = enabled
        self.isUnlocked = !enabled
    }

    public var biometryDisplayName: String {
        let context = LAContext()
        var error: NSError?
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
        switch context.biometryType {
        case .faceID: return "Face ID"
        case .touchID: return "Touch ID"
        case .opticID: return "Optic ID"
        default: return L10n.t("biometric.passcode")
        }
    }

    public var biometrySystemImage: String {
        let context = LAContext()
        var error: NSError?
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
        switch context.biometryType {
        case .faceID: return "faceid"
        case .touchID: return "touchid"
        case .opticID: return "opticid"
        default: return "lock.shield"
        }
    }

    public func lockIfNeeded() {
        guard isLockEnabled else { return }
        isUnlocked = false
    }

    public func unlock() async {
        guard isLockEnabled else {
            isUnlocked = true
            return
        }
        lastError = nil
        let context = LAContext()
        context.localizedCancelTitle = L10n.t("common.cancel")
        let reason = L10n.t("biometric.reason")

        var policyError: NSError?
        let policy: LAPolicy = context.canEvaluatePolicy(
            .deviceOwnerAuthenticationWithBiometrics,
            error: &policyError
        ) ? .deviceOwnerAuthenticationWithBiometrics : .deviceOwnerAuthentication

        do {
            let success = try await context.evaluatePolicy(policy, localizedReason: reason)
            isUnlocked = success
        } catch {
            isUnlocked = false
            lastError = error.localizedDescription
        }
    }
}
