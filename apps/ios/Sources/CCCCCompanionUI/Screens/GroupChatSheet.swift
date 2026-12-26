import CCCCCompanionCore
import SwiftUI

#if os(iOS)
import UIKit
#endif

/// 轻量群聊抽屉（Apple HIG 极简克制风格）：
/// - 点击任意主机的工作组即可查看最近 ~24 条对话，并主动通过文字或语音向 `@foreman`、`@all` 或活跃成员发新指令；
/// - 复用 `CompanionStore` 按群草稿持久防丢、按群收件人记忆、幂等离线队列与 Rust SSE 静默同步。
public struct GroupChatSheet: View {
    let group: GroupSummary
    @Bindable var store: CompanionStore
    @Environment(\.dismiss) private var dismiss

    @State private var messageText: String
    @State private var dictationPrefix: String = ""
    @State private var selectedRecipient: String
    @State private var isSending: Bool = false
    @State private var suppressNextAutoRefresh: Bool = false
    @State private var dictation = SpeechDictationService()
    @FocusState private var isComposerFocused: Bool

    public init(group: GroupSummary, store: CompanionStore) {
        self.group = group
        self.store = store
        let draftKey = CompanionStore.groupChatDraftKey(hostId: group.hostId, groupId: group.groupId)
        self._messageText = State(initialValue: store.draft(for: draftKey))
        self._selectedRecipient = State(
            initialValue: store.lastRecipient(forHostId: group.hostId, groupId: group.groupId)
        )
    }

    private var threadKey: String {
        "\(group.hostId)::\(group.groupId)"
    }

    private var draftKey: String {
        CompanionStore.groupChatDraftKey(hostId: group.hostId, groupId: group.groupId)
    }

    private var messages: [ThreadMessage] {
        store.threadMessagesByKey[threadKey] ?? []
    }

    private var isLoading: Bool {
        store.loadingThreadKeys.contains(threadKey)
    }

    /// 供用户一键切换的极简收件人列表：`@foreman` / `@all` + 已选成员 + 最近在群里发言过的成员。
    private var recipientOptions: [String] {
        var result = ["@foreman", "@all"]
        var seen = Set(result)
        let current = selectedRecipient.trimmingCharacters(in: .whitespacesAndNewlines)
        if !current.isEmpty, !seen.contains(current) {
            seen.insert(current)
            result.append(current)
        }
        for msg in messages.reversed() where !msg.isUser {
            let sender = msg.sender.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !sender.isEmpty, sender != "user", sender != "You", !seen.contains(sender) else {
                continue
            }
            seen.insert(sender)
            result.append(sender)
            if result.count >= 6 { break }
        }
        return result
    }

    public var body: some View {
        let _ = store.language
        NavigationStack {
            VStack(spacing: 0) {
                messageTimeline

                Divider().overlay(CompanionTheme.hairline)

                composerBar
            }
            .background(CompanionTheme.canvas.ignoresSafeArea())
            .navigationTitle(group.title)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.t("common.close")) {
                        dictation.stop()
                        dismiss()
                    }
                }
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 1) {
                        Text(group.title)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(CompanionTheme.inkPrimary)
                            .lineLimit(1)
                        Text(subtitleText)
                            .font(.caption2)
                            .foregroundStyle(CompanionTheme.inkTertiary)
                            .lineLimit(1)
                    }
                }
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        Task {
                            await store.loadGroupContextIfNeeded(
                                hostId: group.hostId,
                                groupId: group.groupId,
                                limit: 24,
                                force: true
                            )
                        }
                    } label: {
                        if isLoading {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: "arrow.clockwise")
                                .font(.footnote.weight(.medium))
                                .foregroundStyle(CompanionTheme.inkSecondary)
                        }
                    }
                    .disabled(isLoading)
                    .accessibilityLabel(L10n.t("chat.refresh_a11y"))
                }
            }
            .onChange(of: messageText) { _, newValue in
                store.saveDraft(newValue, for: draftKey)
            }
            .onChange(of: selectedRecipient) { _, newValue in
                store.saveLastRecipient(newValue, forHostId: group.hostId, groupId: group.groupId)
            }
            .onChange(of: store.lastUpdatedAt) { _, _ in
                if suppressNextAutoRefresh {
                    suppressNextAutoRefresh = false
                    return
                }
                Task {
                    await store.loadGroupContextIfNeeded(
                        hostId: group.hostId,
                        groupId: group.groupId,
                        limit: 24,
                        force: true,
                        silent: true
                    )
                }
            }
            .onDisappear {
                dictation.stop()
            }
            .task {
                await store.loadGroupContextIfNeeded(
                    hostId: group.hostId,
                    groupId: group.groupId,
                    limit: 24,
                    force: true
                )
            }
        }
    }

    private var subtitleText: String {
        if group.runningCount > 0 {
            return "\(group.hostName) · \(L10n.f("inbox.working_active_count", group.runningCount))"
        }
        return group.hostName
    }

    // MARK: - Timeline

    private var messageTimeline: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
                    if messages.isEmpty && isLoading {
                        HStack {
                            Spacer()
                            ProgressView()
                                .padding(.vertical, 48)
                            Spacer()
                        }
                    } else if messages.isEmpty {
                        CompanionEmptyStateView(
                            icon: "bubble.left.and.bubble.right",
                            title: L10n.t("chat.empty_messages")
                        )
                        .padding(.top, CompanionTheme.Spacing.lg)
                    } else {
                        ForEach(messages) { msg in
                            messageBubble(msg)
                                .id(msg.id)
                        }
                    }
                }
                .padding(.horizontal, CompanionTheme.Spacing.md)
                .padding(.vertical, CompanionTheme.Spacing.md)
            }
            .scrollDismissesKeyboard(.interactively)
            .refreshable {
                await store.loadGroupContextIfNeeded(
                    hostId: group.hostId,
                    groupId: group.groupId,
                    limit: 24,
                    force: true
                )
            }
            .onChange(of: messages.last?.id) { _, lastId in
                guard let lastId else { return }
                withAnimation(CompanionMotion.quick) {
                    proxy.scrollTo(lastId, anchor: .bottom)
                }
            }
            .onAppear {
                if let lastId = messages.last?.id {
                    proxy.scrollTo(lastId, anchor: .bottom)
                }
            }
        }
    }

    private func messageBubble(_ msg: ThreadMessage) -> some View {
        HStack {
            if msg.isUser { Spacer(minLength: 44) }

            VStack(alignment: msg.isUser ? .trailing : .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(msg.isUser ? L10n.t("chat.you") : msg.sender)
                        .font(.caption2.weight(.semibold).monospaced())
                        .foregroundStyle(CompanionTheme.inkTertiary)
                    Text(CompactRelativeTime.string(from: msg.timestamp))
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(CompanionTheme.inkTertiary.opacity(0.8))
                }

                CompanionMarkdownText(msg.text, isInverseSurface: msg.isUser)
                    .font(.subheadline)
                    .foregroundStyle(msg.isUser ? CompanionTheme.inkInverse : CompanionTheme.inkPrimary)
                    .textSelection(.enabled)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .fill(msg.isUser ? CompanionTheme.accentCharcoal : CompanionTheme.secondarySurface)
                    )
                    .contextMenu {
                        Button {
                            #if os(iOS)
                            UIPasteboard.general.string = msg.text
                            #endif
                            CompanionHaptics.selection()
                            store.showBanner(L10n.t("chat.copied"))
                        } label: {
                            Label(L10n.t("chat.copy_message"), systemImage: "doc.on.doc")
                        }

                        if !msg.isUser {
                            let senderName = msg.sender.trimmingCharacters(in: .whitespacesAndNewlines)
                            if !senderName.isEmpty && senderName != "user" {
                                Button {
                                    selectedRecipient = senderName
                                    CompanionHaptics.selection()
                                    isComposerFocused = true
                                } label: {
                                    Label(
                                        L10n.f("chat.reply_to_sender", senderName),
                                        systemImage: "arrowshape.turn.up.left"
                                    )
                                }
                            }
                        }
                    }
            }

            if !msg.isUser { Spacer(minLength: 44) }
        }
    }

    // MARK: - Composer

    private var composerBar: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let error = dictation.errorMessage {
                Text(error)
                    .font(.caption2)
                    .foregroundStyle(CompanionTheme.errorCrimson)
                    .padding(.horizontal, CompanionTheme.Spacing.md)
            }

            // 极简收件人轻切换条
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(recipientOptions, id: \.self) { recipient in
                        let isSelected = selectedRecipient == recipient
                        Button {
                            selectedRecipient = recipient
                            CompanionHaptics.selection()
                        } label: {
                            Text(recipient)
                                .font(.caption2.weight(isSelected ? .semibold : .medium).monospaced())
                                .foregroundStyle(
                                    isSelected ? CompanionTheme.inkInverse : CompanionTheme.inkSecondary
                                )
                                .padding(.horizontal, 10)
                                .padding(.vertical, 5)
                                .background(
                                    Capsule()
                                        .fill(isSelected ? CompanionTheme.accentCharcoal : CompanionTheme.secondarySurface)
                                )
                        }
                        .buttonStyle(TactileButtonStyle())
                    }
                }
                .padding(.horizontal, CompanionTheme.Spacing.md)
            }
            .padding(.top, 8)

            HStack(alignment: .bottom, spacing: CompanionTheme.Spacing.xs) {
                Button {
                    CompanionHaptics.lightImpact()
                    if !dictation.isRecording {
                        dictationPrefix = messageText
                    }
                    Task {
                        let base = dictationPrefix
                        await dictation.toggleRecording { text in
                            messageText = Self.mergeDictation(prefix: base, spoken: text)
                        }
                    }
                } label: {
                    Image(systemName: dictation.isRecording ? "stop.circle.fill" : "mic")
                        .font(.system(size: 18, weight: .medium))
                        .foregroundStyle(
                            dictation.isRecording
                                ? CompanionTheme.errorCrimson
                                : CompanionTheme.inkSecondary
                        )
                        .frame(width: 36, height: 36)
                        .background(
                            Circle()
                                .fill(
                                    dictation.isRecording
                                        ? CompanionTheme.errorCrimson.opacity(0.12)
                                        : CompanionTheme.secondarySurface
                                )
                        )
                }
                .buttonStyle(TactileButtonStyle())
                .accessibilityLabel(
                    dictation.isRecording
                        ? L10n.t("detail.dictate_stop_a11y")
                        : L10n.t("detail.dictate_start_a11y")
                )

                TextField(
                    L10n.f("chat.message_placeholder", selectedRecipient),
                    text: $messageText,
                    axis: .vertical
                )
                .lineLimit(1...4)
                .font(.subheadline)
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .fill(CompanionTheme.secondarySurface)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
                )
                .focused($isComposerFocused)

                Button {
                    sendCurrentMessage()
                } label: {
                    Group {
                        if isSending {
                            ProgressView()
                                .tint(CompanionTheme.inkInverse)
                                .controlSize(.small)
                        } else {
                            Image(systemName: "arrow.up")
                                .font(.system(size: 15, weight: .bold))
                                .foregroundStyle(CompanionTheme.inkInverse)
                        }
                    }
                    .frame(width: 36, height: 36)
                    .background(
                        Circle()
                            .fill(
                                normalizedTextOrNil == nil || isSending
                                    ? CompanionTheme.inkTertiary.opacity(0.35)
                                    : CompanionTheme.accentCharcoal
                            )
                    )
                }
                .disabled(normalizedTextOrNil == nil || isSending)
                .buttonStyle(TactileButtonStyle())
                .accessibilityLabel(L10n.t("chat.send_a11y"))
            }
            .padding(.horizontal, CompanionTheme.Spacing.md)
            .padding(.bottom, 10)
        }
        .background(CompanionTheme.canvas)
    }

    private var normalizedTextOrNil: String? {
        let trimmed = messageText.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    private func sendCurrentMessage() {
        guard let text = normalizedTextOrNil, !isSending else { return }
        dictation.stop()
        isSending = true
        suppressNextAutoRefresh = true
        CompanionHaptics.success()
        Task {
            defer { isSending = false }
            let accepted = await store.sendGroupMessage(
                hostId: group.hostId,
                groupId: group.groupId,
                recipient: selectedRecipient,
                text: text
            )
            if accepted {
                messageText = ""
                dictationPrefix = ""
            } else {
                suppressNextAutoRefresh = false
            }
        }
    }

    private static func mergeDictation(prefix: String, spoken: String) -> String {
        let trimmedSpoken = spoken.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedSpoken.isEmpty else { return prefix }
        let trimmedPrefix = prefix.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedPrefix.isEmpty else { return trimmedSpoken }
        let needsSpace = trimmedPrefix.last?.isASCII == true && trimmedSpoken.first?.isASCII == true
        return needsSpace ? "\(trimmedPrefix) \(trimmedSpoken)" : "\(trimmedPrefix)\(trimmedSpoken)"
    }
}
