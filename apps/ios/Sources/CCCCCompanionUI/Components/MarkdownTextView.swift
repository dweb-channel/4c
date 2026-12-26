import SwiftUI

/// 轻量原生 Markdown 文本渲染组件：
/// - 基于系统 `AttributedString(markdown:)`，零第三方依赖；
/// - 采用 `.inlineOnlyPreservingWhitespace` 完整保留换行与缩进，同时渲染加粗、斜体、行内代码与可点链接；
/// - 边缘语法解析失败时静默回退纯文本，绝不吞字。
public struct CompanionMarkdownText: View {
    let text: String
    let isInverseSurface: Bool

    public init(_ text: String, isInverseSurface: Bool = false) {
        self.text = text
        self.isInverseSurface = isInverseSurface
    }

    public var body: some View {
        Group {
            if let attributed = Self.renderAttributed(text) {
                Text(attributed)
            } else {
                Text(text)
            }
        }
        .tint(isInverseSurface ? CompanionTheme.inkInverse : CompanionTheme.inkPrimary)
    }

    private static func renderAttributed(_ raw: String) -> AttributedString? {
        guard !raw.isEmpty else { return nil }
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace
        )
        return try? AttributedString(markdown: raw, options: options)
    }
}
