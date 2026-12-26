import CCCCCompanionCore
import SwiftUI

/// 极简顶部筛选条：
/// - 单 Host 且活跃待办 Group ≤ 1 时完全隐藏，不占任何首屏高度；
/// - 多 Host 时仅占单行轻盈切换；多 Group 时同行右侧收进紧凑筛选菜单（单 Host 多 Group 则直接单行轻切换）。
public struct FilterBarView: View {
    @Environment(\.locale) private var locale
    let hosts: [HostRecord]
    let hostStates: [String: HostConnectionState]
    let groups: [GroupSummary]
    @Binding var selectedHostId: String?
    @Binding var selectedGroupKey: String?

    public init(
        hosts: [HostRecord],
        hostStates: [String: HostConnectionState],
        groups: [GroupSummary],
        selectedHostId: Binding<String?>,
        selectedGroupKey: Binding<String?>
    ) {
        self.hosts = hosts
        self.hostStates = hostStates
        self.groups = groups
        self._selectedHostId = selectedHostId
        self._selectedGroupKey = selectedGroupKey
    }

    /// 仅统计有待办的 Group（或当前已选中的 Group），避免空组堆满首屏。
    private var visibleGroups: [GroupSummary] {
        groups.filter { $0.needsYouCount > 0 || $0.id == selectedGroupKey }
    }

    private var showHostSwitcher: Bool {
        hosts.count > 1 || selectedHostId != nil
    }

    private var showGroupFilter: Bool {
        visibleGroups.count > 1 || selectedGroupKey != nil
    }

    public var isVisible: Bool {
        showHostSwitcher || showGroupFilter
    }

    private var selectedGroupTitle: String {
        guard let selectedGroupKey,
              let match = groups.first(where: { $0.id == selectedGroupKey })
        else {
            return L10n.t("common.all_groups")
        }
        return match.title
    }

    public var body: some View {
        let _ = locale
        if isVisible {
            HStack(spacing: CompanionTheme.Spacing.xs) {
                if showHostSwitcher {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            compactChip(
                                title: L10n.t("common.all"),
                                isSelected: selectedHostId == nil,
                                dotState: nil
                            ) {
                                withAnimation(CompanionMotion.snappy) {
                                    selectedHostId = nil
                                    selectedGroupKey = nil
                                }
                                CompanionHaptics.selection()
                            }

                            ForEach(hosts) { host in
                                let state = hostStates[host.hostId] ?? (host.isRevoked ? .revoked : .online)
                                compactChip(
                                    title: host.displayName,
                                    isSelected: selectedHostId == host.hostId,
                                    dotState: state
                                ) {
                                    withAnimation(CompanionMotion.snappy) {
                                        selectedHostId = (selectedHostId == host.hostId) ? nil : host.hostId
                                        selectedGroupKey = nil
                                    }
                                    CompanionHaptics.selection()
                                }
                            }
                        }
                        .padding(.leading, CompanionTheme.Spacing.md)
                        .padding(.trailing, showGroupFilter ? 18 : CompanionTheme.Spacing.md)
                    }
                    .mask {
                        if showGroupFilter {
                            HStack(spacing: 0) {
                                Color.black
                                LinearGradient(
                                    colors: [.black, .clear],
                                    startPoint: .leading,
                                    endPoint: .trailing
                                )
                                .frame(width: 18)
                            }
                        } else {
                            Color.black
                        }
                    }

                    if showGroupFilter {
                        groupMenuButton
                            .padding(.trailing, CompanionTheme.Spacing.md)
                    }
                } else if showGroupFilter {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            compactChip(
                                title: L10n.t("common.all"),
                                isSelected: selectedGroupKey == nil,
                                dotState: nil
                            ) {
                                withAnimation(CompanionMotion.snappy) {
                                    selectedGroupKey = nil
                                }
                                CompanionHaptics.selection()
                            }

                            ForEach(visibleGroups) { group in
                                compactChip(
                                    title: group.title,
                                    count: group.needsYouCount > 0 ? group.needsYouCount : nil,
                                    isSelected: selectedGroupKey == group.id,
                                    dotState: nil
                                ) {
                                    withAnimation(CompanionMotion.snappy) {
                                        selectedGroupKey = (selectedGroupKey == group.id) ? nil : group.id
                                    }
                                    CompanionHaptics.selection()
                                }
                            }
                        }
                        .padding(.horizontal, CompanionTheme.Spacing.md)
                    }
                }
            }
        }
    }

    private var groupMenuButton: some View {
        Menu {
            Button {
                withAnimation(CompanionMotion.snappy) {
                    selectedGroupKey = nil
                }
                CompanionHaptics.selection()
            } label: {
                if selectedGroupKey == nil {
                    Label(L10n.t("common.all_groups"), systemImage: "checkmark")
                } else {
                    Text(L10n.t("common.all_groups"))
                }
            }

            Divider()

            ForEach(visibleGroups) { group in
                Button {
                    withAnimation(CompanionMotion.snappy) {
                        selectedGroupKey = (selectedGroupKey == group.id) ? nil : group.id
                    }
                    CompanionHaptics.selection()
                } label: {
                    let labelText = group.needsYouCount > 0
                        ? "\(group.title) (\(group.needsYouCount))"
                        : group.title
                    if selectedGroupKey == group.id {
                        Label(labelText, systemImage: "checkmark")
                    } else {
                        Text(labelText)
                    }
                }
            }
        } label: {
            HStack(spacing: 4) {
                Text(selectedGroupTitle)
                    .font(.caption.weight(selectedGroupKey == nil ? .medium : .semibold))
                    .lineLimit(1)
                Image(systemName: "chevron.down")
                    .font(.system(size: 9, weight: .semibold))
            }
            .foregroundStyle(
                selectedGroupKey == nil ? CompanionTheme.inkSecondary : CompanionTheme.inkInverse
            )
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(
                Capsule()
                    .fill(
                        selectedGroupKey == nil
                            ? CompanionTheme.groupedSurface
                            : CompanionTheme.accentCharcoal
                    )
            )
        }
        .accessibilityLabel(L10n.t("inbox.filter_group_a11y"))
    }

    private func compactChip(
        title: String,
        count: Int? = nil,
        isSelected: Bool,
        dotState: HostConnectionState?,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                if let dotState {
                    HostStatusDot(state: dotState)
                }
                Text(title)
                    .font(.caption.weight(isSelected ? .semibold : .medium))
                    .lineLimit(1)
                if let count {
                    Text("\(count)")
                        .font(.caption2.weight(.semibold).monospacedDigit())
                        .opacity(isSelected ? 0.82 : 0.65)
                }
            }
            .foregroundStyle(isSelected ? CompanionTheme.inkInverse : CompanionTheme.inkSecondary)
            .padding(.horizontal, 11)
            .padding(.vertical, 6)
            .background(
                Capsule()
                    .fill(isSelected ? CompanionTheme.accentCharcoal : CompanionTheme.groupedSurface)
            )
        }
        .buttonStyle(TactileButtonStyle())
    }
}
