import CCCCCompanionCore
import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

/// CCCC 原生 iOS 设计令牌：沿用 CCCC Web 炭黑克制美学，深度自适应系统深浅色与 Dynamic Type。
public enum CompanionTheme {
    // MARK: - Surface Palette

    public static var canvas: Color {
        adaptiveColor(light: 0xFFFFFF, dark: 0x0C0D0F)
    }

    public static var secondarySurface: Color {
        adaptiveColor(light: 0xF5F5F4, dark: 0x16181C)
    }

    public static var elevatedSurface: Color {
        adaptiveColor(light: 0xFFFFFF, dark: 0x1B1D22)
    }

    public static var subtleFill: Color {
        adaptiveColor(light: 0xEFEFED, dark: 0x22252C)
    }

    public static var hairline: Color {
        adaptiveColor(light: 0xE2E5EB, dark: 0x272A32)
    }

    public static var strongHairline: Color {
        adaptiveColor(light: 0xCDD3DC, dark: 0x353944)
    }

    // MARK: - Typography Ink

    public static var inkPrimary: Color {
        adaptiveColor(light: 0x1C1D21, dark: 0xF4F5F7)
    }

    public static var inkSecondary: Color {
        adaptiveColor(light: 0x4E5666, dark: 0xA6AEBC)
    }

    public static var inkTertiary: Color {
        adaptiveColor(light: 0x7A8394, dark: 0x757D8C)
    }

    public static var inkInverse: Color {
        adaptiveColor(light: 0xFFFFFF, dark: 0x111215)
    }

    // MARK: - Semantic Accents (克制使用，只承载明确状态)

    public static var accentCharcoal: Color {
        adaptiveColor(light: 0x1F2024, dark: 0xF4F5F7)
    }

    public static var approvalAmber: Color {
        adaptiveColor(light: 0xD97706, dark: 0xF59E0B)
    }

    public static var errorCrimson: Color {
        adaptiveColor(light: 0xC52A42, dark: 0xF43F5E)
    }

    public static var settledEmerald: Color {
        adaptiveColor(light: 0x059669, dark: 0x10B981)
    }

    public static func tint(for kind: NeedsYouKind) -> Color {
        switch kind {
        case .waitingApproval: return approvalAmber
        case .waitingReply: return accentCharcoal
        case .memberError: return errorCrimson
        case .doneUnread: return settledEmerald
        }
    }

    // MARK: - Layout Metrics

    public enum Spacing {
        public static let xxs: CGFloat = 4
        public static let xs: CGFloat = 8
        public static let sm: CGFloat = 12
        public static let md: CGFloat = 16
        public static let lg: CGFloat = 20
        public static let xl: CGFloat = 28
    }

    public enum Radius {
        public static let chip: CGFloat = 999
        public static let control: CGFloat = 10
        public static let card: CGFloat = 14
        public static let sheet: CGFloat = 20
    }

    // MARK: - Adaptive Color Helper

    private static func adaptiveColor(light: UInt32, dark: UInt32) -> Color {
        #if canImport(UIKit)
        Color(
            UIColor { traits in
                let hex = traits.userInterfaceStyle == .dark ? dark : light
                return UIColor(hex: hex)
            }
        )
        #else
        Color(hex: light)
        #endif
    }
}

#if canImport(UIKit)
private extension UIColor {
    convenience init(hex: UInt32) {
        let r = CGFloat((hex >> 16) & 0xFF) / 255.0
        let g = CGFloat((hex >> 8) & 0xFF) / 255.0
        let b = CGFloat(hex & 0xFF) / 255.0
        self.init(red: r, green: g, blue: b, alpha: 1.0)
    }
}
#else
private extension Color {
    init(hex: UInt32) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(red: r, green: g, blue: b)
    }
}
#endif
