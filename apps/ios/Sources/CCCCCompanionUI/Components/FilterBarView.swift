import CCCCCompanionCore
import SwiftUI

/// 顶部 Host / Group 横向筛选胶囊条：零多余装饰，一键切换全局或单 Host/单 Group 视图。
public struct FilterBarView: View {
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

    public var body: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.xs) {
            if hosts.count > 1 {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: CompanionTheme.Spacing.xs) {
                        filterChip(
                            title: "All hosts",
                            isSelected: selectedHostId == nil,
                            dotState: nil,
                            badgeCount: nil
                        ) {
                            withAnimation(CompanionMotion.snappy) {
                                selectedHostId = nil
                                selectedGroupKey = nil
                            }
                            CompanionHaptics.selection()
                        }

                        ForEach(hosts) { host in
                            let state = hostStates[host.hostId] ?? (host.isRevoked ? .revoked : .online)
                            filterChip(
                                title: host.displayName,
                                isSelected: selectedHostId == host.hostId,
                                dotState: state,
                                badgeCount: nil
                            ) {
                                withAnimation(CompanionMotion.snappy) {
                                    if selectedHostId == host.hostId {
                                        selectedHostId = nil
                                    } else {
                                        selectedHostId = host.hostId
                                    }
                                    selectedGroupKey = nil
                                }
                                CompanionHaptics.selection()
                            }
                        }
                    }
                    .padding(.horizontal, CompanionTheme.Spacing.md)
                }
            }

            if !groups.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: CompanionTheme.Spacing.xs) {
                        groupChip(
                            title: "All groups",
                            count: nil,
                            isSelected: selectedGroupKey == nil
                        ) {
                            withAnimation(CompanionMotion.snappy) {
                                selectedGroupKey = nil
                            }
                            CompanionHaptics.selection()
                        }

                        ForEach(groups) { group in
                            groupChip(
                                title: group.title,
                                count: group.needsYouCount > 0 ? group.needsYouCount : nil,
                                isSelected: selectedGroupKey == group.id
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

    private func filterChip(
        title: String,
        isSelected: Bool,
        dotState: HostConnectionState?,
        badgeCount: Int?,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if let dotState {
                    HostStatusDot(state: dotState)
                }
                Text(title)
                    .font(.subheadline.weight(isSelected ? .semibold : .medium))
                    .lineLimit(1)
                if let badgeCount, badgeCount > 0 {
                    Text("\(badgeCount)")
                        .font(.caption2.weight(.semibold).monospacedDigit())
                        .opacity(0.8)
                }
            }
            .foregroundStyle(isSelected ? CompanionTheme.inkInverse : CompanionTheme.inkPrimary)
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .background(
                Capsule()
                    .fill(isSelected ? CompanionTheme.accentCharcoal : CompanionTheme.secondarySurface)
            )
            .overlay(
                Capsule()
                    .strokeBorder(
                        isSelected ? Color.clear : CompanionTheme.hairline,
                        lineWidth: 0.75
                    )
            )
        }
        .buttonStyle(TactileButtonStyle())
    }

    private func groupChip(
        title: String,
        count: Int?,
        isSelected: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(title)
                    .font(.caption.weight(isSelected ? .semibold : .medium))
                    .lineLimit(1)
                if let count {
                    Text("\(count)")
                        .font(.caption2.weight(.semibold).monospacedDigit())
                        .foregroundStyle(
                            isSelected ? CompanionTheme.inkInverse.opacity(0.85) : CompanionTheme.approvalAmber
                        )
                }
            }
            .foregroundStyle(isSelected ? CompanionTheme.inkInverse : CompanionTheme.inkSecondary)
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(
                Capsule()
                    .fill(isSelected ? CompanionTheme.accentCharcoal : Color.clear)
            )
            .overlay(
                Capsule()
                    .strokeBorder(
                        isSelected ? Color.clear : CompanionTheme.hairline,
                        lineWidth: 0.75
                    )
            )
        }
        .buttonStyle(TactileButtonStyle())
    }
}
