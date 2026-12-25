import CCCCCompanionCore
import SwiftUI

/// 首屏：跨 Host `Needs You` 收件箱。
///
/// 布局结构：
/// - 顶部原生大标题导航栏 + 右侧 Hosts 管理与 QR 扫码入口；
/// - 搜索框 + 横向 Host/Group 筛选胶囊；
/// - 若存在离线排队动作或单 Host 异常，以克制内联条提示（不阻断其他 Host）；
/// - 虚拟化 `LazyVStack` 按三组组织：`Needs you`、`Working`、`Settled`。
public struct NeedsYouInboxView: View {
    @Bindable var store: CompanionStore
    let onSelectRow: (InboxRowModel) -> Void
    let onOpenHosts: () -> Void
    let onOpenPairing: () -> Void

    @State private var showSettled = true

    public init(
        store: CompanionStore,
        onSelectRow: @escaping (InboxRowModel) -> Void,
        onOpenHosts: @escaping () -> Void,
        onOpenPairing: @escaping () -> Void
    ) {
        self.store = store
        self.onSelectRow = onSelectRow
        self.onOpenHosts = onOpenHosts
        self.onOpenPairing = onOpenPairing
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: CompanionTheme.Spacing.lg, pinnedViews: []) {
                FilterBarView(
                    hosts: store.hosts,
                    hostStates: store.hostStates,
                    groups: store.filteredGroups,
                    selectedHostId: $store.selectedHostId,
                    selectedGroupKey: $store.selectedGroupKey
                )
                .padding(.top, 4)

                // 单 Host 离线/撤销与离线队列内联条（彼此隔离，绝不遮挡正常 Host 数据）
                if !store.pendingOfflineActions.isEmpty || !store.unhealthyHosts.isEmpty {
                    statusStrip
                        .padding(.horizontal, CompanionTheme.Spacing.md)
                }

                // 分组 1：Needs you
                needsYouSection

                // 分组 2：Working（活跃运行中的工作组）
                if !store.workingGroups.isEmpty {
                    workingSection
                }

                // 分组 3：Settled（已完成待阅或刚处理的条目）
                if !store.settledRows.isEmpty {
                    settledSection
                }
            }
            .padding(.bottom, CompanionTheme.Spacing.xl)
        }
        .background(CompanionTheme.canvas.ignoresSafeArea())
        .refreshable {
            await store.refreshAll()
        }
        .searchable(
            text: $store.searchQuery,
            placement: .automatic,
            prompt: "Search hosts, groups, or summaries"
        )
        .navigationTitle("Needs you")
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                Button(action: onOpenHosts) {
                    HStack(spacing: 5) {
                        Circle()
                            .fill(hostsIndicatorColor)
                            .frame(width: 7, height: 7)
                        Text("Hosts")
                            .font(.subheadline.weight(.medium))
                    }
                    .foregroundStyle(CompanionTheme.inkPrimary)
                }
                .accessibilityLabel("Manage paired hosts")

                Button(action: onOpenPairing) {
                    Image(systemName: "qrcode.viewfinder")
                        .font(.body.weight(.medium))
                        .foregroundStyle(CompanionTheme.inkPrimary)
                }
                .accessibilityLabel("Scan pairing QR code")
            }
        }
    }

    // MARK: - Sections

    private var needsYouSection: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
            sectionHeader(
                title: InboxSectionBucket.needsYou.title,
                count: store.needsYouRows.count
            )

            if store.hosts.isEmpty {
                CompanionEmptyStateView(
                    icon: "qrcode.viewfinder",
                    title: "No hosts paired",
                    actionTitle: "Pair a host",
                    action: onOpenPairing
                )
            } else if store.needsYouRows.isEmpty {
                CompanionEmptyStateView(
                    icon: "checkmark.circle",
                    title: store.searchQuery.isEmpty ? "All clear" : "No matching items"
                )
            } else {
                LazyVStack(spacing: CompanionTheme.Spacing.sm) {
                    ForEach(store.needsYouRows) { row in
                        NeedsYouRowCard(
                            row: row,
                            isSettled: false,
                            onTap: {
                                CompanionHaptics.lightImpact()
                                onSelectRow(row)
                            },
                            onApprove: {
                                CompanionHaptics.success()
                                Task {
                                    withAnimation(CompanionMotion.snappy) {
                                        // 触发列表平滑过渡
                                    }
                                    await store.approve(item: row.item)
                                }
                            },
                            onDeny: {
                                CompanionHaptics.warning()
                                Task {
                                    await store.deny(item: row.item)
                                }
                            },
                            onSelectOption: { option in
                                CompanionHaptics.success()
                                Task {
                                    await store.selectOption(item: row.item, option: option)
                                }
                            }
                        )
                        .transition(.asymmetric(
                            insertion: .opacity.combined(with: .move(edge: .top)),
                            removal: .opacity.combined(with: .scale(scale: 0.97))
                        ))
                    }
                }
                .padding(.horizontal, CompanionTheme.Spacing.md)
                .animation(CompanionMotion.snappy, value: store.needsYouRows.map(\.id))
            }
        }
    }

    private var workingSection: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
            sectionHeader(
                title: InboxSectionBucket.working.title,
                count: store.workingGroups.count
            )

            LazyVStack(spacing: 0) {
                ForEach(Array(store.workingGroups.enumerated()), id: \.element.id) { index, group in
                    HStack(spacing: CompanionTheme.Spacing.sm) {
                        Circle()
                            .fill(CompanionTheme.settledEmerald)
                            .frame(width: 7, height: 7)

                        VStack(alignment: .leading, spacing: 2) {
                            Text(group.title)
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(CompanionTheme.inkPrimary)
                                .lineLimit(1)
                            Text(group.hostName)
                                .font(.caption)
                                .foregroundStyle(CompanionTheme.inkTertiary)
                                .lineLimit(1)
                        }

                        Spacer()

                        Text("\(group.runningCount) active")
                            .font(.caption.weight(.medium).monospacedDigit())
                            .foregroundStyle(CompanionTheme.inkSecondary)
                    }
                    .padding(.horizontal, CompanionTheme.Spacing.md)
                    .padding(.vertical, 11)
                    .contentShape(Rectangle())
                    .onTapGesture {
                        withAnimation(CompanionMotion.snappy) {
                            store.selectedHostId = group.hostId
                            store.selectedGroupKey = group.id
                        }
                        CompanionHaptics.selection()
                    }

                    if index < store.workingGroups.count - 1 {
                        Divider()
                            .overlay(CompanionTheme.hairline)
                            .padding(.leading, CompanionTheme.Spacing.md + 19)
                    }
                }
            }
            .background(
                RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                    .fill(CompanionTheme.secondarySurface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                    .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
            )
            .padding(.horizontal, CompanionTheme.Spacing.md)
        }
    }

    private var settledSection: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
            Button {
                withAnimation(CompanionMotion.snappy) {
                    showSettled.toggle()
                }
            } label: {
                HStack(spacing: 6) {
                    sectionTitleLabel(
                        title: InboxSectionBucket.settled.title,
                        count: store.settledRows.count
                    )
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(CompanionTheme.inkTertiary)
                        .rotationEffect(.degrees(showSettled ? 90 : 0))
                }
                .padding(.horizontal, CompanionTheme.Spacing.md)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showSettled {
                LazyVStack(spacing: CompanionTheme.Spacing.xs) {
                    ForEach(store.settledRows) { row in
                        NeedsYouRowCard(
                            row: row,
                            isSettled: true,
                            onTap: {
                                CompanionHaptics.lightImpact()
                                onSelectRow(row)
                            },
                            onApprove: {},
                            onDeny: {},
                            onSelectOption: { _ in }
                        )
                    }
                }
                .padding(.horizontal, CompanionTheme.Spacing.md)
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
    }

    // MARK: - Inline Status Strip

    private var statusStrip: some View {
        VStack(spacing: CompanionTheme.Spacing.xs) {
            if !store.pendingOfflineActions.isEmpty {
                HStack(spacing: CompanionTheme.Spacing.xs) {
                    Image(systemName: "arrow.triangle.2.circlepath")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(CompanionTheme.approvalAmber)
                    Text("\(store.pendingOfflineActions.count) queued offline")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(CompanionTheme.inkPrimary)
                    Spacer()
                    Button("Retry") {
                        Task { await store.flushOfflineQueue() }
                    }
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkPrimary)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 9)
                .background(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .fill(CompanionTheme.approvalAmber.opacity(0.10))
                )
            }

            if !store.unhealthyHosts.isEmpty {
                let names = store.unhealthyHosts.map(\.displayName).joined(separator: ", ")
                Button(action: onOpenHosts) {
                    HStack(spacing: CompanionTheme.Spacing.xs) {
                        Image(systemName: "wifi.exclamationmark")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(CompanionTheme.errorCrimson)
                        Text("\(names) unreachable")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(CompanionTheme.inkPrimary)
                            .lineLimit(1)
                        Spacer()
                        Image(systemName: "chevron.right")
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(CompanionTheme.inkTertiary)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .fill(CompanionTheme.errorCrimson.opacity(0.08))
                    )
                }
                .buttonStyle(.plain)
            }
        }
    }

    // MARK: - Helpers

    private func sectionHeader(title: String, count: Int) -> some View {
        sectionTitleLabel(title: title, count: count)
            .padding(.horizontal, CompanionTheme.Spacing.md)
    }

    private func sectionTitleLabel(title: String, count: Int) -> some View {
        HStack(spacing: 6) {
            Text(title)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(CompanionTheme.inkSecondary)
                .textCase(.uppercase)
                .tracking(0.4)
            if count > 0 {
                Text("\(count)")
                    .font(.caption2.weight(.semibold).monospacedDigit())
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(
                        Capsule().fill(CompanionTheme.subtleFill)
                    )
            }
        }
    }

    private var hostsIndicatorColor: Color {
        if store.hosts.isEmpty { return CompanionTheme.inkTertiary }
        if !store.unhealthyHosts.isEmpty { return CompanionTheme.approvalAmber }
        return CompanionTheme.settledEmerald
    }
}
