import CCCCCompanionCore
import SwiftUI

/// 极简平铺列表行（Apple Mail / Linear Inbox 风格）：
/// 去卡片化、无彩色大胶囊，仅保留三层核心信息：
/// 1. 左侧 6px 语义状态点 + 清晰高对比摘要（最多 2 行）；
/// 2. 单行克制元信息（单 Host 自动省略 Host 名，无 toolName 噪音）；
/// 3. 按需出现的最直接操作（审批 / 快选）；普通待回复整行可点，右侧极轻箭头引导。
public struct NeedsYouRowCard: View {
    @Environment(\.locale) private var locale
    let row: InboxRowModel
    let isSettled: Bool
    let showHostName: Bool
    let isStaleRequester: Bool
    let isDismissing: Bool
    let showBottomDivider: Bool
    let onTap: () -> Void
    let onApprove: () -> Void
    let onDeny: () -> Void
    let onSelectOption: (QuickOption) -> Void
    let onDismiss: (() -> Void)?

    public init(
        row: InboxRowModel,
        isSettled: Bool = false,
        showHostName: Bool = true,
        isStaleRequester: Bool = false,
        isDismissing: Bool = false,
        showBottomDivider: Bool = false,
        onTap: @escaping () -> Void,
        onApprove: @escaping () -> Void,
        onDeny: @escaping () -> Void,
        onSelectOption: @escaping (QuickOption) -> Void,
        onDismiss: (() -> Void)? = nil
    ) {
        self.row = row
        self.isSettled = isSettled
        self.showHostName = showHostName
        self.isStaleRequester = isStaleRequester
        self.isDismissing = isDismissing
        self.showBottomDivider = showBottomDivider
        self.onTap = onTap
        self.onApprove = onApprove
        self.onDeny = onDeny
        self.onSelectOption = onSelectOption
        self.onDismiss = onDismiss
    }

    private var canDismissRequest: Bool {
        !isSettled
            && !row.item.isResolved
            && row.item.kind == .waitingReply
            && (row.item.sourceEventId?.isEmpty == false)
            && onDismiss != nil
    }

    private var showsInlineActions: Bool {
        guard !isSettled && !row.item.isResolved else { return false }
        if isStaleRequester && canDismissRequest {
            return true
        }
        return QuickChoiceStrip.hasInlineActions(for: row.item)
    }

    private var statusDotColor: Color {
        if isSettled || row.item.isResolved {
            return CompanionTheme.inkTertiary.opacity(0.45)
        }
        if isStaleRequester {
            return CompanionTheme.approvalAmber
        }
        return CompanionTheme.tint(for: row.item.kind)
    }

    private var metadataLine: String {
        var parts: [String] = []
        if showHostName {
            parts.append(row.hostName)
        }
        if !row.groupTitle.isEmpty {
            parts.append(row.groupTitle)
        }
        if !row.item.actorId.isEmpty {
            parts.append(row.item.actorId)
        }
        parts.append(CompactRelativeTime.string(from: row.item.since))
        return parts.joined(separator: " · ")
    }

    public var body: some View {
        let _ = locale
        HStack(alignment: .top, spacing: 12) {
            Circle()
                .fill(statusDotColor)
                .frame(width: 6, height: 6)
                .padding(.top, 8)
                .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .top, spacing: 8) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(row.item.displaySummary)
                            .font(isSettled ? .subheadline : .body.weight(.medium))
                            .foregroundStyle(
                                isSettled ? CompanionTheme.inkSecondary : CompanionTheme.inkPrimary
                            )
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                            .fixedSize(horizontal: false, vertical: true)

                        HStack(spacing: 5) {
                            Text(metadataLine)
                                .font(.caption)
                                .foregroundStyle(CompanionTheme.inkTertiary)
                                .lineLimit(1)

                            if row.hasPendingOfflineAction {
                                Image(systemName: "clock.arrow.circlepath")
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(CompanionTheme.approvalAmber)
                                    .accessibilityLabel(L10n.t("inbox.queued_offline_a11y"))
                            }

                            if row.hasDraft && !isSettled {
                                Image(systemName: "pencil.line")
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(CompanionTheme.inkSecondary)
                                    .accessibilityLabel(L10n.t("inbox.draft_a11y"))
                            }
                        }
                    }

                    Spacer(minLength: 4)

                    if !showsInlineActions {
                        Image(systemName: "chevron.right")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(CompanionTheme.inkTertiary.opacity(0.55))
                            .padding(.top, 5)
                    }
                }
                .contentShape(Rectangle())
                .onTapGesture(perform: onTap)

                if isStaleRequester && canDismissRequest {
                    staleRequesterStrip
                        .padding(.top, 4)
                } else if showsInlineActions {
                    QuickChoiceStrip(
                        item: row.item,
                        onApprove: onApprove,
                        onDeny: onDeny,
                        onSelectOption: onSelectOption,
                        onOpenReply: onTap
                    )
                    .padding(.top, 4)
                }
            }
        }
        .padding(.horizontal, CompanionTheme.Spacing.md)
        .padding(.vertical, isSettled ? 11 : 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .onTapGesture {
            if !showsInlineActions {
                onTap()
            }
        }
        .overlay(alignment: .bottom) {
            if showBottomDivider {
                Rectangle()
                    .fill(CompanionTheme.hairline)
                    .frame(height: 0.5)
                    .padding(.leading, 34)
            }
        }
        .contextMenu {
            if canDismissRequest, let onDismiss {
                Button(role: .destructive, action: onDismiss) {
                    Label(L10n.t("action.dismiss_request"), systemImage: "xmark.circle")
                }
            }
        }
    }

    private var staleRequesterStrip: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(L10n.t("detail.stale_requester_hint"))
                .font(.caption)
                .foregroundStyle(CompanionTheme.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)

            if let onDismiss {
                Button(action: onDismiss) {
                    HStack(spacing: 6) {
                        if isDismissing {
                            ProgressView()
                                .controlSize(.mini)
                                .tint(CompanionTheme.errorCrimson)
                        }
                        Text(
                            isDismissing
                                ? L10n.t("action.dismissing_request")
                                : L10n.t("action.dismiss_request")
                        )
                        .font(.footnote.weight(.semibold))
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .foregroundStyle(CompanionTheme.errorCrimson)
                    .background(
                        Capsule()
                            .fill(CompanionTheme.errorCrimson.opacity(0.10))
                    )
                }
                .disabled(isDismissing)
                .buttonStyle(TactileButtonStyle())
            }
        }
    }
}
