import CCCCCompanionCore
import SwiftUI

/// 极简内联快捷操作区：
/// - `waitingApproval`：左对齐紧凑 `Approve` / `Deny` 双操作；
/// - `waitingReply` 且含快捷选项：最多 3 个轻盈紧凑快选条，去重边框；
/// - 普通待回复 / 异常：不堆叠冗余按钮，轻点整行直达 `ActionDetailSheet`。
public struct QuickChoiceStrip: View {
    @Environment(\.locale) private var locale
    let item: NeedsYouItem
    let onApprove: () -> Void
    let onDeny: () -> Void
    let onSelectOption: (QuickOption) -> Void
    let onOpenReply: () -> Void

    public init(
        item: NeedsYouItem,
        onApprove: @escaping () -> Void,
        onDeny: @escaping () -> Void,
        onSelectOption: @escaping (QuickOption) -> Void,
        onOpenReply: @escaping () -> Void
    ) {
        self.item = item
        self.onApprove = onApprove
        self.onDeny = onDeny
        self.onSelectOption = onSelectOption
        self.onOpenReply = onOpenReply
    }

    /// 供父级判断是否需要额外展示内联动作区。
    public static func hasInlineActions(for item: NeedsYouItem) -> Bool {
        switch item.kind {
        case .waitingApproval:
            return true
        case .waitingReply:
            return !item.quickOptions.isEmpty
        case .memberError, .doneUnread:
            return false
        }
    }

    public var body: some View {
        let _ = locale
        switch item.kind {
        case .waitingApproval:
            HStack(spacing: 8) {
                Button(action: onApprove) {
                    Text(L10n.t("action.approve"))
                        .font(.footnote.weight(.semibold))
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .foregroundStyle(CompanionTheme.inkInverse)
                        .background(
                            Capsule()
                                .fill(CompanionTheme.accentCharcoal)
                        )
                }
                .buttonStyle(TactileButtonStyle())

                Button(action: onDeny) {
                    Text(L10n.t("action.deny"))
                        .font(.footnote.weight(.medium))
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .foregroundStyle(CompanionTheme.errorCrimson)
                        .background(
                            Capsule()
                                .fill(CompanionTheme.errorCrimson.opacity(0.09))
                        )
                }
                .buttonStyle(TactileButtonStyle())

                Spacer(minLength: 0)
            }

        case .waitingReply:
            let options = item.quickOptions
            if !options.isEmpty {
                VStack(alignment: .leading, spacing: 5) {
                    ForEach(options.prefix(3)) { option in
                        Button {
                            onSelectOption(option)
                        } label: {
                            HStack(spacing: 8) {
                                Text(option.id)
                                    .font(.caption2.weight(.semibold).monospaced())
                                    .foregroundStyle(
                                        option.isRecommended
                                            ? CompanionTheme.inkInverse
                                            : CompanionTheme.inkSecondary
                                    )
                                    .frame(width: 18, height: 18)
                                    .background(
                                        Circle()
                                            .fill(
                                                option.isRecommended
                                                    ? CompanionTheme.accentCharcoal
                                                    : CompanionTheme.subtleFill
                                            )
                                    )
                                Text(option.label)
                                    .font(.footnote.weight(option.isRecommended ? .semibold : .regular))
                                    .foregroundStyle(CompanionTheme.inkPrimary)
                                    .lineLimit(1)
                                Spacer(minLength: 4)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 7)
                            .background(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .fill(CompanionTheme.secondarySurface)
                            )
                        }
                        .buttonStyle(TactileButtonStyle())
                    }
                }
            }

        case .memberError, .doneUnread:
            EmptyView()
        }
    }
}
