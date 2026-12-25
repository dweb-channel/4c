import SwiftUI

/// Face ID / Touch ID 全屏隐私遮罩层（切换后台或启用锁定时平滑覆盖，防止敏感内容在多任务卡片暴露）。
public struct BiometricLockOverlay: View {
    @Bindable var biometric: BiometricAuthService

    public init(biometric: BiometricAuthService) {
        self.biometric = biometric
    }

    public var body: some View {
        ZStack {
            Rectangle()
                .fill(.ultraThinMaterial)
                .ignoresSafeArea()

            VStack(spacing: CompanionTheme.Spacing.md) {
                Image(systemName: biometric.biometrySystemImage)
                    .font(.system(size: 38, weight: .light))
                    .foregroundStyle(CompanionTheme.inkPrimary)

                Text("CCCC Locked")
                    .font(.headline)
                    .foregroundStyle(CompanionTheme.inkPrimary)

                if let error = biometric.lastError {
                    Text(error)
                        .font(.caption)
                        .foregroundStyle(CompanionTheme.inkSecondary)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 32)
                }

                Button {
                    Task { await biometric.unlock() }
                } label: {
                    Text("Unlock with \(biometric.biometryDisplayName)")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(CompanionTheme.inkInverse)
                        .padding(.horizontal, 20)
                        .padding(.vertical, 11)
                        .background(
                            Capsule().fill(CompanionTheme.accentCharcoal)
                        )
                }
                .buttonStyle(TactileButtonStyle())
                .padding(.top, 4)
            }
        }
        .transition(.opacity)
        .task {
            await biometric.unlock()
        }
    }
}
