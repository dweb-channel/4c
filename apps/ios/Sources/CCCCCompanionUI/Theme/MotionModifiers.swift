import CCCCCompanionCore
import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

/// 统一动效曲线：确保每个元素的进入、退出和反馈都有连贯的物理节奏。
public enum CompanionMotion {
    public static let snappy = Animation.snappy(duration: 0.26, extraBounce: 0.02)
    public static let smooth = Animation.smooth(duration: 0.30)
    public static let quick = Animation.easeOut(duration: 0.16)
}

/// 原生触觉反馈工具（仅在关键状态变化触发，克制不滥用）。
@MainActor
public enum CompanionHaptics {
    public static func selection() {
        #if os(iOS)
        let generator = UISelectionFeedbackGenerator()
        generator.selectionChanged()
        #endif
    }

    public static func success() {
        #if os(iOS)
        let generator = UINotificationFeedbackGenerator()
        generator.notificationOccurred(.success)
        #endif
    }

    public static func warning() {
        #if os(iOS)
        let generator = UINotificationFeedbackGenerator()
        generator.notificationOccurred(.warning)
        #endif
    }

    public static func lightImpact() {
        #if os(iOS)
        let generator = UIImpactFeedbackGenerator(style: .light)
        generator.impactOccurred()
        #endif
    }
}

/// 轻盈的按压缩放按钮样式，提供即时的手指触感反馈。
public struct TactileButtonStyle: ButtonStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.97 : 1.0)
            .opacity(configuration.isPressed ? 0.86 : 1.0)
            .animation(CompanionMotion.quick, value: configuration.isPressed)
    }
}

/// 简短紧凑的相对时间文本（支持三语，不占用额外视觉宽度）。
public enum CompactRelativeTime {
    public static func string(
        from isoString: String,
        now: Date = Date(),
        language: CompanionLanguage? = nil
    ) -> String {
        guard let date = ISO8601DateParser.parse(isoString) else { return "" }
        return string(from: date, now: now, language: language)
    }

    public static func string(
        from date: Date,
        now: Date = Date(),
        language: CompanionLanguage? = nil
    ) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(date)))
        if seconds < 45 { return L10n.t("common.now", language: language) }
        if seconds < 3_600 { return L10n.f("time.minutes_short", seconds / 60, language: language) }
        if seconds < 86_400 { return L10n.f("time.hours_short", seconds / 3_600, language: language) }
        return L10n.f("time.days_short", seconds / 86_400, language: language)
    }
}
