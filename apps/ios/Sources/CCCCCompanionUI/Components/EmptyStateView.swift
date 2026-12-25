import SwiftUI

/// 克制零冗余的空状态视图。
public struct CompanionEmptyStateView: View {
    let icon: String
    let title: String
    let actionTitle: String?
    let action: (() -> Void)?

    public init(
        icon: String,
        title: String,
        actionTitle: String? = nil,
        action: (() -> Void)? = nil
    ) {
        self.icon = icon
        self.title = title
        self.actionTitle = actionTitle
        self.action = action
    }

    public var body: some View {
        VStack(spacing: CompanionTheme.Spacing.sm) {
            Image(systemName: icon)
                .font(.system(size: 28, weight: .light))
                .foregroundStyle(CompanionTheme.inkTertiary)

            Text(title)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(CompanionTheme.inkSecondary)

            if let actionTitle, let action {
                Button(action: action) {
                    Text(actionTitle)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(CompanionTheme.inkInverse)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 9)
                        .background(
                            Capsule().fill(CompanionTheme.accentCharcoal)
                        )
                }
                .buttonStyle(TactileButtonStyle())
                .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
    }
}
