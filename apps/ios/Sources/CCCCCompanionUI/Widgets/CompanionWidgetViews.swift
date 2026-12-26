import CCCCCompanionCore
import SwiftUI

#if os(iOS) && canImport(WidgetKit)
import WidgetKit
#endif

#if os(iOS) && canImport(ActivityKit)
import ActivityKit
#endif

/// 桌面小组件视图（Small / Medium / Lock Screen 复用），展示跨 Host 等待计数与最紧急条目。
public struct NeedsYouWidgetContentView: View {
    public let snapshot: CompanionWidgetSnapshot
    public let isCompact: Bool

    public init(snapshot: CompanionWidgetSnapshot, isCompact: Bool) {
        self.snapshot = snapshot
        self.isCompact = isCompact
    }

    public var body: some View {
        let lang = CompanionLanguagePreference.reloadFromStorage()
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text(L10n.t("inbox.title", language: lang))
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkSecondary)
                Spacer()
                Text("\(snapshot.onlineHostsCount)/\(snapshot.totalHostsCount)")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(CompanionTheme.inkTertiary)
            }

            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("\(snapshot.totalNeedsYouCount)")
                    .font(.system(size: isCompact ? 34 : 30, weight: .bold, design: .rounded))
                    .monospacedDigit()
                    .foregroundStyle(CompanionTheme.inkPrimary)

                if !isCompact {
                    HStack(spacing: 8) {
                        if snapshot.waitingApprovalCount > 0 {
                            miniCount(
                                L10n.f("widget.approval_count", snapshot.waitingApprovalCount, language: lang),
                                color: CompanionTheme.approvalAmber
                            )
                        }
                        if snapshot.waitingReplyCount > 0 {
                            miniCount(
                                L10n.f("widget.reply_count", snapshot.waitingReplyCount, language: lang),
                                color: CompanionTheme.inkPrimary
                            )
                        }
                        if snapshot.memberErrorCount > 0 {
                            miniCount(
                                L10n.f("widget.error_count", snapshot.memberErrorCount, language: lang),
                                color: CompanionTheme.errorCrimson
                            )
                        }
                    }
                }
            }

            if !isCompact, !snapshot.topItems.isEmpty {
                Divider().overlay(CompanionTheme.hairline)
                VStack(alignment: .leading, spacing: 5) {
                    ForEach(snapshot.topItems.prefix(2)) { item in
                        Link(destination: item.deepLinkURL) {
                            HStack(spacing: 6) {
                                Circle()
                                    .fill(CompanionTheme.tint(for: item.kind))
                                    .frame(width: 6, height: 6)
                                Text(item.summary)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(CompanionTheme.inkPrimary)
                                    .lineLimit(1)
                                Spacer(minLength: 4)
                                Text(item.hostName)
                                    .font(.caption2)
                                    .foregroundStyle(CompanionTheme.inkTertiary)
                                    .lineLimit(1)
                            }
                        }
                    }
                }
            } else if snapshot.totalNeedsYouCount == 0 {
                Text(L10n.t("widget.all_clear_hosts", language: lang))
                    .font(.caption)
                    .foregroundStyle(CompanionTheme.inkTertiary)
            } else if isCompact, let first = snapshot.topItems.first {
                Text(first.summary)
                    .font(.caption)
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .lineLimit(2)
            }

            Spacer(minLength: 0)
        }
        .padding(2)
    }

    private func miniCount(_ text: String, color: Color) -> some View {
        HStack(spacing: 3) {
            Circle().fill(color).frame(width: 5, height: 5)
            Text(text)
                .font(.caption2.weight(.medium))
                .foregroundStyle(CompanionTheme.inkSecondary)
        }
    }
}

#if os(iOS) && canImport(ActivityKit)
/// 锁屏 Live Activity 横幅视图。
public struct NeedsYouLiveActivityLockScreenView: View {
    public let state: NeedsYouActivityAttributes.ContentState

    public init(state: NeedsYouActivityAttributes.ContentState) {
        self.state = state
    }

    public var body: some View {
        let lang = CompanionLanguagePreference.reloadFromStorage()
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text("CCCC")
                        .font(.caption2.weight(.bold))
                        .foregroundStyle(CompanionTheme.inkSecondary)
                    Text("· \(state.leadHostName)")
                        .font(.caption2.weight(.medium))
                        .foregroundStyle(CompanionTheme.inkTertiary)
                }
                Text(state.leadSummary)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkPrimary)
                    .lineLimit(1)
            }

            Spacer(minLength: 8)

            VStack(alignment: .trailing, spacing: 2) {
                Text("\(state.totalNeedsYouCount)")
                    .font(.title2.weight(.bold).monospacedDigit())
                    .foregroundStyle(CompanionTheme.inkPrimary)
                Text(L10n.t("widget.waiting_label", language: lang))
                    .font(.caption2)
                    .foregroundStyle(CompanionTheme.inkTertiary)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .widgetURL(state.deepLinkURL)
    }
}
#endif
