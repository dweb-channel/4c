import CCCCCompanionCore
import SwiftUI

/// 极简语义状态胶囊，只传递类型与紧急程度，绝不堆叠装饰。
public struct KindPill: View {
    @Environment(\.locale) private var locale
    private let kind: NeedsYouKind

    public init(kind: NeedsYouKind) {
        self.kind = kind
    }

    public var body: some View {
        let _ = locale
        let tint = CompanionTheme.tint(for: kind)
        HStack(spacing: 4) {
            Circle()
                .fill(tint)
                .frame(width: 6, height: 6)
            Text(kind.shortLabel)
                .font(.caption2.weight(.semibold))
                .foregroundStyle(kind == .waitingReply ? CompanionTheme.inkPrimary : tint)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(
            Capsule()
                .fill(tint.opacity(kind == .waitingReply ? 0.08 : 0.12))
        )
    }
}

/// Host 在线/离线/撤销指示圆点。
public struct HostStatusDot: View {
    @Environment(\.locale) private var locale
    private let state: HostConnectionState

    public init(state: HostConnectionState) {
        self.state = state
    }

    public var body: some View {
        let _ = locale
        Circle()
            .fill(color)
            .frame(width: 7, height: 7)
            .accessibilityLabel(state.label)
    }

    private var color: Color {
        switch state {
        case .online: return CompanionTheme.settledEmerald
        case .syncing: return CompanionTheme.approvalAmber
        case .offline: return CompanionTheme.inkTertiary
        case .revoked: return CompanionTheme.errorCrimson
        }
    }
}
