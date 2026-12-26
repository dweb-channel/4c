import CCCCCompanionCore
import SwiftUI

/// 条目处理详情 Sheet：
/// - 聚焦「当前决策 + 一键操作 + 文字/语音快捷回复」；
/// - 群聊最近消息默认折叠，仅在用户主动展开时按需懒加载（绝不预拉逐字稿）。
public struct ActionDetailSheet: View {
    let row: InboxRowModel
    @Bindable var store: CompanionStore
    let onOpenGroupChat: ((GroupSummary) -> Void)?
    @Environment(\.dismiss) private var dismiss

    @State private var replyText: String = ""
    @State private var dictationPrefix: String = ""
    @State private var showGroupContext: Bool = false
    @State private var isSubmitting: Bool = false
    @State private var showDismissConfirm: Bool = false
    @State private var dictation = SpeechDictationService()
    @FocusState private var isComposerFocused: Bool

    public init(
        row: InboxRowModel,
        store: CompanionStore,
        onOpenGroupChat: ((GroupSummary) -> Void)? = nil
    ) {
        self.row = row
        self.store = store
        self.onOpenGroupChat = onOpenGroupChat
        self._replyText = State(initialValue: store.draft(for: row.id))
    }

    private var threadKey: String {
        "\(row.item.hostId)::\(row.item.groupId)"
    }

    private var canDismissRequest: Bool {
        row.item.kind == .waitingReply
            && !row.item.isResolved
            && (row.item.sourceEventId?.isEmpty == false)
    }

    private var isStaleRequester: Bool {
        store.staleRequesterItemIds.contains(row.id)
    }

    private var isDismissing: Bool {
        store.dismissingItemIds.contains(row.id)
    }

    public var body: some View {
        let _ = store.language
        NavigationStack {
            VStack(spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: CompanionTheme.Spacing.lg) {
                        headerMeta
                        summaryBlock
                        primaryActionsBlock
                        lazyContextDisclosure
                    }
                    .padding(CompanionTheme.Spacing.md)
                }

                Divider().overlay(CompanionTheme.hairline)

                composerBar
            }
            .background(CompanionTheme.canvas.ignoresSafeArea())
            .navigationTitle(row.groupTitle)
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
                if canDismissRequest || onOpenGroupChat != nil {
                    ToolbarItemGroup(placement: .primaryAction) {
                        if canDismissRequest {
                            Button {
                                dictation.stop()
                                showDismissConfirm = true
                            } label: {
                                Text(L10n.t("action.dismiss_request"))
                                    .font(.subheadline.weight(.medium))
                                    .foregroundStyle(CompanionTheme.errorCrimson)
                            }
                            .disabled(isSubmitting || isDismissing)
                        }
                        if let onOpenGroupChat {
                            Button {
                                dictation.stop()
                                CompanionHaptics.lightImpact()
                                let targetGroup = store.groupSummary(
                                    hostId: row.item.hostId,
                                    groupId: row.item.groupId,
                                    fallbackHostName: row.hostName,
                                    fallbackTitle: row.groupTitle
                                )
                                onOpenGroupChat(targetGroup)
                            } label: {
                                Image(systemName: "bubble.left.and.bubble.right")
                                    .font(.footnote.weight(.medium))
                                    .foregroundStyle(CompanionTheme.inkPrimary)
                            }
                            .accessibilityLabel(L10n.t("detail.open_chat_a11y"))
                        }
                    }
                }
            }
            .confirmationDialog(
                L10n.t("detail.dismiss_confirm_title"),
                isPresented: $showDismissConfirm,
                titleVisibility: .visible
            ) {
                Button(L10n.t("action.dismiss_request"), role: .destructive) {
                    performDismissRequest()
                }
                Button(L10n.t("common.cancel"), role: .cancel) {}
            } message: {
                Text(L10n.t("detail.dismiss_confirm_message"))
            }
            .onChange(of: replyText) { _, newValue in
                store.saveDraft(newValue, for: row.id)
            }
            .onDisappear {
                dictation.stop()
            }
            .task {
                if row.item.kind == .doneUnread && !row.item.isResolved {
                    await store.markRead(item: row.item)
                }
            }
        }
    }

    // MARK: - Subviews

    private var headerMeta: some View {
        HStack(spacing: 8) {
            KindPill(kind: row.item.kind)
            Text(row.hostName)
                .font(.caption.weight(.medium))
                .foregroundStyle(CompanionTheme.inkSecondary)
            Text("·")
                .foregroundStyle(CompanionTheme.inkTertiary)
            Text(row.item.actorId)
                .font(.caption.monospaced())
                .foregroundStyle(CompanionTheme.inkSecondary)
            Spacer()
            Text(CompactRelativeTime.string(from: row.item.since))
                .font(.caption.monospacedDigit())
                .foregroundStyle(CompanionTheme.inkTertiary)
        }
    }

    private var summaryBlock: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
            Text(row.item.displaySummary)
                .font(.title3.weight(.semibold))
                .foregroundStyle(CompanionTheme.inkPrimary)
                .fixedSize(horizontal: false, vertical: true)

            if let detail = row.item.detailPrompt,
               !detail.isEmpty,
               detail != row.item.summary,
               detail != row.item.displaySummary
            {
                let isCodeLike = row.item.kind == .waitingApproval || row.item.kind == .memberError
                Group {
                    if isCodeLike {
                        Text(detail)
                            .font(.footnote.monospaced())
                    } else {
                        CompanionMarkdownText(detail)
                            .font(.subheadline)
                    }
                }
                .foregroundStyle(CompanionTheme.inkSecondary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(CompanionTheme.Spacing.sm)
                .background(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .fill(CompanionTheme.secondarySurface)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
                )
            }
        }
    }

    @ViewBuilder
    private var primaryActionsBlock: some View {
        if row.item.kind == .waitingApproval && !row.item.isResolved {
            HStack(spacing: CompanionTheme.Spacing.sm) {
                Button {
                    guard !isSubmitting else { return }
                    dictation.stop()
                    isSubmitting = true
                    CompanionHaptics.success()
                    Task {
                        defer { isSubmitting = false }
                        let accepted = await store.approve(item: row.item, note: normalizedReplyOrNil)
                        if accepted { dismiss() }
                    }
                } label: {
                    Label(L10n.t("action.approve"), systemImage: "checkmark")
                        .font(.body.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 12)
                        .foregroundStyle(CompanionTheme.inkInverse)
                        .background(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                .fill(CompanionTheme.accentCharcoal)
                        )
                }
                .disabled(isSubmitting)
                .buttonStyle(TactileButtonStyle())

                Button {
                    guard !isSubmitting else { return }
                    dictation.stop()
                    isSubmitting = true
                    CompanionHaptics.warning()
                    Task {
                        defer { isSubmitting = false }
                        let accepted = await store.deny(item: row.item, reason: normalizedReplyOrNil)
                        if accepted { dismiss() }
                    }
                } label: {
                    Text(L10n.t("action.deny"))
                        .font(.body.weight(.semibold))
                        .frame(minWidth: 96)
                        .padding(.vertical, 12)
                        .padding(.horizontal, 16)
                        .foregroundStyle(CompanionTheme.errorCrimson)
                        .background(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                .fill(CompanionTheme.errorCrimson.opacity(0.10))
                        )
                }
                .disabled(isSubmitting)
                .buttonStyle(TactileButtonStyle())
            }
        } else if isStaleRequester && canDismissRequest {
            VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
                Text(L10n.t("detail.stale_requester_hint"))
                    .font(.subheadline)
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .fixedSize(horizontal: false, vertical: true)

                Button(role: .destructive) {
                    performDismissRequest()
                } label: {
                    HStack(spacing: 6) {
                        if isDismissing {
                            ProgressView()
                                .controlSize(.small)
                                .tint(CompanionTheme.errorCrimson)
                        }
                        Text(
                            isDismissing
                                ? L10n.t("action.dismissing_request")
                                : L10n.t("action.dismiss_request")
                        )
                        .font(.body.weight(.semibold))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .foregroundStyle(CompanionTheme.errorCrimson)
                    .background(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .fill(CompanionTheme.errorCrimson.opacity(0.10))
                    )
                }
                .disabled(isSubmitting || isDismissing)
                .buttonStyle(TactileButtonStyle())
            }
        } else if !row.item.quickOptions.isEmpty && !row.item.isResolved {
            VStack(alignment: .leading, spacing: CompanionTheme.Spacing.xs) {
                ForEach(row.item.quickOptions) { option in
                    Button {
                        guard !isSubmitting else { return }
                        dictation.stop()
                        isSubmitting = true
                        CompanionHaptics.success()
                        Task {
                            defer { isSubmitting = false }
                            let accepted = await store.selectOption(
                                item: row.item,
                                option: option,
                                note: normalizedReplyOrNil
                            )
                            if accepted { dismiss() }
                        }
                    } label: {
                        HStack(alignment: .top, spacing: 10) {
                            Text(option.id)
                                .font(.caption.weight(.bold).monospaced())
                                .foregroundStyle(
                                    option.isRecommended
                                        ? CompanionTheme.inkInverse
                                        : CompanionTheme.inkSecondary
                                )
                                .frame(width: 24, height: 24)
                                .background(
                                    Circle()
                                        .fill(
                                            option.isRecommended
                                                ? CompanionTheme.accentCharcoal
                                                : CompanionTheme.subtleFill
                                        )
                                )

                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Text(option.label)
                                        .font(.subheadline.weight(.semibold))
                                        .foregroundStyle(CompanionTheme.inkPrimary)
                                    if option.isRecommended {
                                        Text(L10n.t("action.recommended"))
                                            .font(.caption2.weight(.semibold))
                                            .foregroundStyle(CompanionTheme.settledEmerald)
                                    }
                                }
                                if let consequence = option.consequence, !consequence.isEmpty {
                                    Text(consequence)
                                        .font(.caption)
                                        .foregroundStyle(CompanionTheme.inkSecondary)
                                        .multilineTextAlignment(.leading)
                                }
                            }
                            Spacer()
                        }
                        .padding(12)
                        .background(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                                .fill(CompanionTheme.secondarySurface)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                                .strokeBorder(
                                    option.isRecommended
                                        ? CompanionTheme.strongHairline
                                        : CompanionTheme.hairline,
                                    lineWidth: option.isRecommended ? 1 : 0.75
                                )
                        )
                    }
                    .disabled(isSubmitting)
                    .buttonStyle(TactileButtonStyle())
                }
            }
        } else if row.item.kind == .doneUnread && !row.item.isResolved {
            Button {
                guard !isSubmitting else { return }
                isSubmitting = true
                CompanionHaptics.success()
                Task {
                    defer { isSubmitting = false }
                    await store.markRead(item: row.item)
                    dismiss()
                }
            } label: {
                Label(L10n.t("action.mark_read"), systemImage: "checkmark")
                    .font(.subheadline.weight(.semibold))
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 11)
                    .foregroundStyle(CompanionTheme.inkInverse)
                    .background(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .fill(CompanionTheme.accentCharcoal)
                    )
            }
            .disabled(isSubmitting)
            .buttonStyle(TactileButtonStyle())
        }
    }

    /// 按需懒加载最近消息上下文：默认折叠，展开时才发起单群轻量请求。
    private var lazyContextDisclosure: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
            Button {
                withAnimation(CompanionMotion.snappy) {
                    showGroupContext.toggle()
                }
                if showGroupContext {
                    Task {
                        await store.loadGroupContextIfNeeded(
                            hostId: row.item.hostId,
                            groupId: row.item.groupId,
                            force: true
                        )
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    Text(L10n.t("detail.recent_context"))
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(CompanionTheme.inkSecondary)
                    Spacer()
                    if store.loadingThreadKeys.contains(threadKey) {
                        ProgressView()
                            .controlSize(.small)
                    } else {
                        Image(systemName: "chevron.right")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(CompanionTheme.inkTertiary)
                            .rotationEffect(.degrees(showGroupContext ? 90 : 0))
                    }
                }
                .padding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showGroupContext {
                let messages = store.threadMessagesByKey[threadKey] ?? []
                if messages.isEmpty && !store.loadingThreadKeys.contains(threadKey) {
                    Text(L10n.t("detail.no_recent_messages"))
                        .font(.caption)
                        .foregroundStyle(CompanionTheme.inkTertiary)
                } else {
                    VStack(alignment: .leading, spacing: CompanionTheme.Spacing.xs) {
                        ForEach(messages) { msg in
                            VStack(alignment: .leading, spacing: 3) {
                                HStack {
                                    Text(msg.sender)
                                        .font(.caption.weight(.semibold).monospaced())
                                        .foregroundStyle(
                                            msg.isUser
                                                ? CompanionTheme.inkPrimary
                                                : CompanionTheme.inkSecondary
                                        )
                                    Spacer()
                                    Text(CompactRelativeTime.string(from: msg.timestamp))
                                        .font(.caption2.monospacedDigit())
                                        .foregroundStyle(CompanionTheme.inkTertiary)
                                }
                                CompanionMarkdownText(msg.text)
                                    .font(.subheadline)
                                    .foregroundStyle(CompanionTheme.inkPrimary)
                                    .textSelection(.enabled)
                            }
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(
                                RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                    .fill(
                                        msg.isUser
                                            ? CompanionTheme.subtleFill
                                            : CompanionTheme.secondarySurface
                                    )
                            )
                        }
                    }
                    .transition(.opacity.combined(with: .move(edge: .top)))
                }
            }
        }
    }

    private var composerBar: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let error = dictation.errorMessage {
                Text(error)
                    .font(.caption2)
                    .foregroundStyle(CompanionTheme.errorCrimson)
                    .padding(.horizontal, CompanionTheme.Spacing.md)
            }

            HStack(alignment: .bottom, spacing: CompanionTheme.Spacing.xs) {
                Button {
                    CompanionHaptics.lightImpact()
                    if !dictation.isRecording {
                        dictationPrefix = replyText
                    }
                    Task {
                        let base = dictationPrefix
                        await dictation.toggleRecording { text in
                            replyText = Self.mergeDictation(prefix: base, spoken: text)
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
                    row.item.kind == .waitingApproval
                        ? L10n.t("detail.optional_note")
                        : L10n.f("detail.reply_placeholder", row.item.actorId),
                    text: $replyText,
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
                    guard let text = normalizedReplyOrNil, !isSubmitting else { return }
                    dictation.stop()
                    isSubmitting = true
                    CompanionHaptics.success()
                    Task {
                        defer { isSubmitting = false }
                        let accepted = await store.reply(to: row.item, text: text)
                        if accepted {
                            dismiss()
                        }
                    }
                } label: {
                    Group {
                        if isSubmitting {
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
                                normalizedReplyOrNil == nil || isSubmitting
                                    ? CompanionTheme.inkTertiary.opacity(0.35)
                                    : CompanionTheme.accentCharcoal
                            )
                    )
                }
                .disabled(normalizedReplyOrNil == nil || isSubmitting)
                .buttonStyle(TactileButtonStyle())
                .accessibilityLabel(L10n.t("detail.reply_a11y_send"))
            }
            .padding(.horizontal, CompanionTheme.Spacing.md)
            .padding(.vertical, 10)
        }
        .background(CompanionTheme.canvas)
    }

    private func performDismissRequest() {
        guard !isSubmitting && !isDismissing else { return }
        dictation.stop()
        CompanionHaptics.warning()
        Task {
            let dismissed = await store.dismissReplyRequest(item: row.item)
            if dismissed {
                dismiss()
            }
        }
    }

    private var normalizedReplyOrNil: String? {
        let trimmed = replyText.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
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
