import CCCCCompanionCore
import SwiftUI

/// 内联快捷操作条：
/// - `waitingApproval`：一键 Approve / Deny
/// - `waitingReply` 且含选项：直接点选选项（推荐项视觉突出）
/// - `waitingReply` / `memberError`：一键打开回复输入
public struct QuickChoiceStrip: View {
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

    public var body: some View {
        switch item.kind {
        case .waitingApproval:
            HStack(spacing: CompanionTheme.Spacing.xs) {
                Button(action: onApprove) {
                    Label("Approve", systemImage: "checkmark")
                        .font(.subheadline.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 9)
                        .foregroundStyle(CompanionTheme.inkInverse)
                        .background(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                .fill(CompanionTheme.accentCharcoal)
                        )
                }
                .buttonStyle(TactileButtonStyle())

                Button(action: onDeny) {
                    Text("Deny")
                        .font(.subheadline.weight(.medium))
                        .frame(minWidth: 76)
                        .padding(.vertical, 9)
                        .padding(.horizontal, 14)
                        .foregroundStyle(CompanionTheme.errorCrimson)
                        .background(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                .fill(CompanionTheme.errorCrimson.opacity(0.09))
                        )
                }
                .buttonStyle(TactileButtonStyle())
            }

        case .waitingReply:
            let options = item.quickOptions
            if !options.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(options.prefix(3)) { option in
                        Button {
                            onSelectOption(option)
                        } label: {
                            HStack(spacing: 8) {
                                Text(option.id)
                                    .font(.caption2.weight(.bold).monospaced())
                                    .foregroundStyle(
                                        option.isRecommended
                                            ? CompanionTheme.inkInverse
                                            : CompanionTheme.inkSecondary
                                    )
                                    .frame(width: 20, height: 20)
                                    .background(
                                        Circle()
                                            .fill(
                                                option.isRecommended
                                                    ? CompanionTheme.accentCharcoal
                                                    : CompanionTheme.subtleFill
                                            )
                                    )
                                Text(option.label)
                                    .font(.subheadline.weight(option.isRecommended ? .semibold : .regular))
                                    .foregroundStyle(CompanionTheme.inkPrimary)
                                    .lineLimit(1)
                                Spacer(minLength: 4)
                                Image(systemName: "arrow.up.right")
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(CompanionTheme.inkTertiary)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(
                                RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                    .fill(CompanionTheme.secondarySurface)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                    .strokeBorder(
                                        option.isRecommended
                                            ? CompanionTheme.strongHairline
                                            : CompanionTheme.hairline,
                                        lineWidth: option.isRecommended ? 1 : 0.75
                                    )
                            )
                        }
                        .buttonStyle(TactileButtonStyle())
                    }
                }
            } else {
                replyTriggerButton(title: "Reply")
            }

        case .memberError:
            replyTriggerButton(title: "Respond")

        case .doneUnread:
            EmptyView()
        }
    }

    private func replyTriggerButton(title: String) -> some View {
        Button(action: onOpenReply) {
            HStack(spacing: 6) {
                Image(systemName: "arrowshape.turn.up.left")
                    .font(.caption.weight(.semibold))
                Text(title)
                    .font(.subheadline.weight(.medium))
                Spacer()
                Image(systemName: "mic")
                    .font(.caption)
                    .foregroundStyle(CompanionTheme.inkTertiary)
            }
            .foregroundStyle(CompanionTheme.inkPrimary)
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(
                RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                    .fill(CompanionTheme.secondarySurface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                    .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
            )
        }
        .buttonStyle(TactileButtonStyle())
    }
}
