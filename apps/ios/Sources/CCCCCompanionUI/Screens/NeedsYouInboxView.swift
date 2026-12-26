import CCCCCompanionCore
import SwiftUI

/// 首屏：极简平铺 `Needs You` 收件箱。
///
/// 布局克制聚焦：
/// - 导航栏大标题 + 右侧轻量 Hosts 入口与 QR 扫码图标；
/// - 搜索框按需下拉展开，不常驻抢占首屏；
/// - 单 Host 且活跃 Group ≤ 1 时隐藏顶部筛选；多 Host/Group 收口为最多 1 行轻切换；
/// - 主体只呈现「现在要你拍板的事」全宽细分隔线平铺流；
/// - `Working` 与 `Settled` 默认折叠收于底部两行极简折叠项，按需展开。
public struct NeedsYouInboxView: View {
    @Bindable var store: CompanionStore
    let onSelectRow: (InboxRowModel) -> Void
    let onOpenHosts: () -> Void
    let onOpenPairing: () -> Void

    @State private var showWorking = false
    @State private var showSettled = false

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

    private var showHostNameInRows: Bool {
        store.hosts.count > 1 && store.selectedHostId == nil
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: []) {
                FilterBarView(
                    hosts: store.hosts,
                    hostStates: store.hostStates,
                    groups: store.filteredGroups,
                    selectedHostId: $store.selectedHostId,
                    selectedGroupKey: $store.selectedGroupKey
                )

                // 单 Host 离线/撤销与离线队列内联条（彼此隔离，绝不遮挡正常 Host 数据）
                if !store.pendingOfflineActions.isEmpty || !store.unhealthyHosts.isEmpty {
                    statusStrip
                        .padding(.horizontal, CompanionTheme.Spacing.md)
                        .padding(.bottom, CompanionTheme.Spacing.sm)
                }

                // 主体：待拍板平铺流
                needsYouStream

                // 底部次要分区：Working 与 Settled 默认折叠，把首屏呼吸感还给核心待办
                if !store.workingGroups.isEmpty || !store.settledRows.isEmpty {
                    secondaryCollapsedSections
                        .padding(.top, CompanionTheme.Spacing.sm)
                }
            }
            .padding(.bottom, CompanionTheme.Spacing.xl)
        }
        .background(CompanionTheme.canvas.ignoresSafeArea())
        .refreshable {
            await store.refreshAll()
        }
        #if os(iOS)
        .searchable(
            text: $store.searchQuery,
            placement: .navigationBarDrawer(displayMode: .automatic),
            prompt: "Search"
        )
        #else
        .searchable(
            text: $store.searchQuery,
            placement: .automatic,
            prompt: "Search"
        )
        #endif
        .navigationTitle("Needs you")
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                Button(action: onOpenHosts) {
                    HStack(spacing: 5) {
                        Circle()
                            .fill(hostsIndicatorColor)
                            .frame(width: 6, height: 6)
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

    // MARK: - Primary Needs You Stream

    @ViewBuilder
    private var needsYouStream: some View {
        if store.hosts.isEmpty {
            CompanionEmptyStateView(
                icon: "qrcode.viewfinder",
                title: "No hosts paired",
                actionTitle: "Pair a host",
                action: onOpenPairing
            )
            .padding(.top, CompanionTheme.Spacing.xl)
        } else if store.needsYouRows.isEmpty {
            CompanionEmptyStateView(
                icon: "checkmark.circle",
                title: store.searchQuery.isEmpty ? "All clear" : "No matching items"
            )
            .padding(.top, CompanionTheme.Spacing.xl)
        } else {
            let rows = store.needsYouRows
            LazyVStack(spacing: 0) {
                insetDivider(leading: 0)

                ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                    NeedsYouRowCard(
                        row: row,
                        isSettled: false,
                        showHostName: showHostNameInRows,
                        onTap: {
                            CompanionHaptics.lightImpact()
                            onSelectRow(row)
                        },
                        onApprove: {
                            CompanionHaptics.success()
                            Task {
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
                        insertion: .opacity,
                        removal: .opacity.combined(with: .move(edge: .top))
                    ))

                    insetDivider(leading: index < rows.count - 1 ? 34 : 0)
                }
            }
            .animation(CompanionMotion.snappy, value: rows.map(\.id))
        }
    }

    // MARK: - Collapsed Secondary Sections (Working / Settled)

    private var secondaryCollapsedSections: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !store.workingGroups.isEmpty {
                collapsibleHeaderRow(
                    title: InboxSectionBucket.working.title,
                    count: store.workingGroups.count,
                    isExpanded: showWorking
                ) {
                    withAnimation(CompanionMotion.snappy) {
                        showWorking.toggle()
                    }
                    CompanionHaptics.selection()
                }

                if showWorking {
                    let groups = store.workingGroups
                    VStack(spacing: 0) {
                        ForEach(Array(groups.enumerated()), id: \.element.id) { index, group in
                            HStack(spacing: 12) {
                                Circle()
                                    .fill(CompanionTheme.settledEmerald)
                                    .frame(width: 6, height: 6)

                                VStack(alignment: .leading, spacing: 2) {
                                    Text(group.title)
                                        .font(.subheadline.weight(.medium))
                                        .foregroundStyle(CompanionTheme.inkPrimary)
                                        .lineLimit(1)
                                    if showHostNameInRows {
                                        Text(group.hostName)
                                            .font(.caption)
                                            .foregroundStyle(CompanionTheme.inkTertiary)
                                            .lineLimit(1)
                                    }
                                }

                                Spacer()

                                Text("\(group.runningCount) active")
                                    .font(.caption.monospacedDigit())
                                    .foregroundStyle(CompanionTheme.inkTertiary)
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

                            if index < groups.count - 1 {
                                insetDivider(leading: 34)
                            }
                        }
                    }
                    .transition(.opacity)
                }

                insetDivider(leading: store.settledRows.isEmpty ? 0 : CompanionTheme.Spacing.md)
            }

            if !store.settledRows.isEmpty {
                collapsibleHeaderRow(
                    title: InboxSectionBucket.settled.title,
                    count: store.settledRows.count,
                    isExpanded: showSettled
                ) {
                    withAnimation(CompanionMotion.snappy) {
                        showSettled.toggle()
                    }
                    CompanionHaptics.selection()
                }

                if showSettled {
                    let settled = store.settledRows
                    LazyVStack(spacing: 0) {
                        ForEach(Array(settled.enumerated()), id: \.element.id) { index, row in
                            NeedsYouRowCard(
                                row: row,
                                isSettled: true,
                                showHostName: showHostNameInRows,
                                onTap: {
                                    CompanionHaptics.lightImpact()
                                    onSelectRow(row)
                                },
                                onApprove: {},
                                onDeny: {},
                                onSelectOption: { _ in }
                            )
                            if index < settled.count - 1 {
                                insetDivider(leading: 34)
                            }
                        }
                    }
                    .transition(.opacity)
                }

                insetDivider(leading: 0)
            }
        }
    }

    private func collapsibleHeaderRow(
        title: String,
        count: Int,
        isExpanded: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text("\(title) · \(count)")
                    .font(.footnote.weight(.medium).monospacedDigit())
                    .foregroundStyle(CompanionTheme.inkSecondary)
                Spacer()
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(CompanionTheme.inkTertiary)
                    .rotationEffect(.degrees(isExpanded ? 90 : 0))
            }
            .padding(.horizontal, CompanionTheme.Spacing.md)
            .padding(.vertical, 12)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: - Inline Status Strip

    private var statusStrip: some View {
        VStack(spacing: 6) {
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
                .padding(.vertical, 8)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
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
                    .padding(.vertical, 8)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(CompanionTheme.errorCrimson.opacity(0.08))
                    )
                }
                .buttonStyle(.plain)
            }
        }
    }

    // MARK: - Helpers

    private func insetDivider(leading: CGFloat) -> some View {
        Rectangle()
            .fill(CompanionTheme.hairline)
            .frame(height: 0.5)
            .padding(.leading, leading)
    }

    private var hostsIndicatorColor: Color {
        if store.hosts.isEmpty { return CompanionTheme.inkTertiary }
        if !store.unhealthyHosts.isEmpty { return CompanionTheme.approvalAmber }
        return CompanionTheme.settledEmerald
    }
}
