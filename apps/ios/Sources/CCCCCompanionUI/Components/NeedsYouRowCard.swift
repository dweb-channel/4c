import CCCCCompanionCore
import SwiftUI

/// 收件箱核心条卡：高密度但不拥挤，采用平实精确的层级和细边框，支持点击进入详情与首页内联一键处理。
public struct NeedsYouRowCard: View {
    let row: InboxRowModel
    let isSettled: Bool
    let onTap: () -> Void
    let onApprove: () -> Void
    let onDeny: () -> Void
    let onSelectOption: (QuickOption) -> Void

    public init(
        row: InboxRowModel,
        isSettled: Bool = false,
        onTap: @escaping () -> Void,
        onApprove: @escaping () -> Void,
        onDeny: @escaping () -> Void,
        onSelectOption: @escaping (QuickOption) -> Void
    ) {
        self.row = row
        self.isSettled = isSettled
        self.onTap = onTap
        self.onApprove = onApprove
        self.onDeny = onDeny
        self.onSelectOption = onSelectOption
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
            // 第一层：精确的来源定位 + 状态胶囊 + 相对时间
            HStack(alignment: .center, spacing: 6) {
                KindPill(kind: row.item.kind)

                Text("\(row.hostName) · \(row.groupTitle)")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .lineLimit(1)

                Spacer(minLength: 4)

                if row.hasPendingOfflineAction {
                    Image(systemName: "clock.arrow.circlepath")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(CompanionTheme.approvalAmber)
                        .accessibilityLabel("Queued offline")
                }

                Text(CompactRelativeTime.string(from: row.item.since))
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(CompanionTheme.inkTertiary)
            }

            // 第二层：高对比核心决策摘要与触发成员
            VStack(alignment: .leading, spacing: 4) {
                Text(row.item.summary)
                    .font(.body.weight(isSettled ? .regular : .medium))
                    .foregroundStyle(isSettled ? CompanionTheme.inkSecondary : CompanionTheme.inkPrimary)
                    .lineLimit(isSettled ? 2 : 3)
                    .multilineTextAlignment(.leading)

                HStack(spacing: 6) {
                    Text(row.item.actorId)
                        .font(.caption.monospaced())
                        .foregroundStyle(CompanionTheme.inkTertiary)

                    if let tool = row.item.toolName, !tool.isEmpty {
                        Text("· \(tool)")
                            .font(.caption.monospaced())
                            .foregroundStyle(CompanionTheme.inkTertiary)
                    }
                }
            }
            .contentShape(Rectangle())
            .onTapGesture(perform: onTap)

            // 第三层：仅待处理条目展示直接动作，Settled 保持克制简洁
            if !isSettled && !row.item.isResolved {
                QuickChoiceStrip(
                    item: row.item,
                    onApprove: onApprove,
                    onDeny: onDeny,
                    onSelectOption: onSelectOption,
                    onOpenReply: onTap
                )
            }
        }
        .padding(CompanionTheme.Spacing.md)
        .background(
            RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                .fill(isSettled ? CompanionTheme.secondarySurface.opacity(0.65) : CompanionTheme.elevatedSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                .strokeBorder(
                    isSettled ? CompanionTheme.hairline.opacity(0.75) : CompanionTheme.hairline,
                    lineWidth: 0.75
                )
        )
    }
}
