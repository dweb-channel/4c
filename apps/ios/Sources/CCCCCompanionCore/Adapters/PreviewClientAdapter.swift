import Foundation

/// 高保真多 Host 本地预览适配器：
/// - 让开发与视觉走查在未连接实体 daemon 时也能体验完整的多 Host 收件箱、一键审批/快选/回复与懒加载上下文；
/// - 真实配对 Host 一旦加入，用户可随时切换或移除预览 Host。
public actor PreviewClientAdapter: ClientCoreAdapter {
    private var summariesByHost: [String: NeedsYouSummary]
    private var threadsByKey: [String: [ThreadMessage]]
    private var processedKeys: Set<String> = []

    public init() {
        let seeded = Self.makeSeededData()
        self.summariesByHost = seeded.summaries
        self.threadsByKey = seeded.threads
    }

    public static func sampleHosts() -> [HostRecord] {
        [
            HostRecord(
                hostId: "host_studio_m4",
                displayName: "Mac Studio",
                baseURL: URL(string: "http://192.168.1.24:8848")!,
                hostPublicKey: "preview-studio-ed25519-pub",
                deviceId: "dev_preview_ios_1",
                deviceName: "iPhone",
                scopes: [.read, .reply, .approve],
                allowedGroups: [],
                pairedAt: ISO8601DateParser.format(Date().addingTimeInterval(-86_400 * 6)),
                lastSyncedAt: Date(),
                isDemo: true
            ),
            HostRecord(
                hostId: "host_build_linux",
                displayName: "Build Box · Tokyo",
                baseURL: URL(string: "http://10.0.4.18:8848")!,
                hostPublicKey: "preview-linux-ed25519-pub",
                deviceId: "dev_preview_ios_2",
                deviceName: "iPhone",
                scopes: [.read, .reply, .approve],
                allowedGroups: [],
                pairedAt: ISO8601DateParser.format(Date().addingTimeInterval(-86_400 * 2)),
                lastSyncedAt: Date(),
                isDemo: true
            ),
        ]
    }

    public func fetchNeedsYou(host: HostRecord) async throws -> NeedsYouSummary {
        guard let summary = summariesByHost[host.hostId] else {
            return NeedsYouSummary(
                hostId: host.hostId,
                generatedAt: ISO8601DateParser.format(),
                totalCount: 0,
                items: [],
                groups: []
            )
        }
        return summary
    }

    public func executeAction(
        _ action: OfflineAction,
        host: HostRecord
    ) async throws -> IdempotentActionReceipt {
        let alreadyProcessed = processedKeys.contains(action.idempotencyKey)
        processedKeys.insert(action.idempotencyKey)

        if !alreadyProcessed, var summary = summariesByHost[host.hostId] {
            let resolutionId = "evt_\(action.idempotencyKey.prefix(8))"
            let updatedItems = summary.items.map { item -> NeedsYouItem in
                guard item.id == action.targetItemId else { return item }
                return NeedsYouItem(
                    hostId: item.hostId,
                    groupId: item.groupId,
                    actorId: item.actorId,
                    kind: .doneUnread,
                    since: ISO8601DateParser.format(),
                    summary: resolvedSummary(for: item, payload: action.payload),
                    actionPayload: item.actionPayload,
                    resolutionEventId: resolutionId
                )
            }
            let updatedGroups = summary.groups.map { group -> GroupNeedsYouCounts in
                let remaining = updatedItems.filter {
                    $0.groupId == group.groupId && $0.kind.defaultBucket == .needsYou && !$0.isResolved
                }.count
                return GroupNeedsYouCounts(
                    groupId: group.groupId,
                    title: group.title,
                    unreadCount: remaining,
                    runningCount: group.runningCount,
                    needsYouCount: remaining
                )
            }
            summary = NeedsYouSummary(
                hostId: summary.hostId,
                generatedAt: ISO8601DateParser.format(),
                totalCount: updatedItems.filter { !$0.isResolved && $0.kind.defaultBucket == .needsYou }.count,
                items: updatedItems,
                groups: updatedGroups
            )
            summariesByHost[host.hostId] = summary

            // 若是文字回复或选项，同步追加到预览懒加载上下文
            if case .reply(_, _, let text) = action.payload {
                let key = "\(host.hostId)::\(action.groupId)"
                var msgs = threadsByKey[key] ?? []
                msgs.append(
                    ThreadMessage(
                        id: resolutionId,
                        sender: "You",
                        isUser: true,
                        text: text,
                        timestamp: ISO8601DateParser.format()
                    )
                )
                threadsByKey[key] = msgs
            }
        }

        return IdempotentActionReceipt(
            idempotencyKey: action.idempotencyKey,
            action: action.payload.actionName,
            replayed: alreadyProcessed
        )
    }

    public func fetchGroupContext(
        host: HostRecord,
        groupId: String,
        limit: Int
    ) async throws -> [ThreadMessage] {
        let key = "\(host.hostId)::\(groupId)"
        let messages = threadsByKey[key] ?? []
        return Array(messages.suffix(limit))
    }

    public func exchangePairing(
        payload: DevicePairingPayload,
        endpoint: URL,
        deviceName: String,
        identity: DeviceSigningIdentity
    ) async throws -> PairingExchangeResponse {
        let device = PairedDeviceView(
            deviceId: "dev_\(UUID().uuidString.prefix(8).lowercased())",
            deviceName: deviceName,
            publicKey: identity.publicKeyBase64,
            scopes: payload.scopes ?? DeviceScope.allCases,
            allowedGroups: [],
            pairedAt: ISO8601DateParser.format()
        )
        return PairingExchangeResponse(
            hostId: payload.hostId,
            device: device,
            deviceToken: "dev_preview_\(UUID().uuidString.lowercased())"
        )
    }

    public func revokeDevice(host: HostRecord, deviceId: String) async throws {
        summariesByHost.removeValue(forKey: host.hostId)
    }

    public func cancelReplyRequest(host: HostRecord, groupId: String, sourceEventId: String) async throws {
        guard var summary = summariesByHost[host.hostId] else { return }
        let updatedItems = summary.items.filter { item in
            !(item.groupId == groupId && item.sourceEventId == sourceEventId)
        }
        let updatedGroups = summary.groups.map { group -> GroupNeedsYouCounts in
            let remaining = updatedItems.filter {
                $0.groupId == group.groupId && $0.kind.defaultBucket == .needsYou && !$0.isResolved
            }.count
            return GroupNeedsYouCounts(
                groupId: group.groupId,
                title: group.title,
                unreadCount: remaining,
                runningCount: group.runningCount,
                needsYouCount: remaining
            )
        }
        summary = NeedsYouSummary(
            hostId: summary.hostId,
            generatedAt: ISO8601DateParser.format(),
            totalCount: updatedItems.filter { !$0.isResolved && $0.kind.defaultBucket == .needsYou }.count,
            items: updatedItems,
            groups: updatedGroups
        )
        summariesByHost[host.hostId] = summary
    }

    public func registerPushToken(
        host: HostRecord,
        request: PushDeviceRegisterRequest
    ) async throws -> PushDeviceView {
        PushDeviceView(
            pushDeviceId: "push_preview_\(host.hostId)",
            deviceId: host.deviceId,
            platform: request.platform,
            sandbox: request.sandbox,
            registeredAt: ISO8601DateParser.format(),
            updatedAt: ISO8601DateParser.format()
        )
    }

    private func resolvedSummary(for item: NeedsYouItem, payload: OfflineActionPayload) -> String {
        switch payload {
        case .approve:
            return "Approved · \(item.summary)"
        case .deny:
            return "Denied · \(item.summary)"
        case .selectOption(_, let optionId, _):
            return "Selected \(optionId) · \(item.summary)"
        case .reply(_, _, let text):
            return "Replied “\(text.prefix(48))”"
        case .markRead:
            return item.summary
        }
    }

    private static func makeSeededData() -> (
        summaries: [String: NeedsYouSummary],
        threads: [String: [ThreadMessage]]
    ) {
        let now = Date()
        let studioHost = "host_studio_m4"
        let linuxHost = "host_build_linux"

        let studioItems: [NeedsYouItem] = [
            NeedsYouItem(
                hostId: studioHost,
                groupId: "g_cccc_core",
                actorId: "release-bot",
                kind: .waitingApproval,
                since: ISO8601DateParser.format(now.addingTimeInterval(-190)),
                summary: "Run cargo release dry-run & sign macOS universal artifact",
                actionPayload: .object([
                    "generation": .string("gen_42"),
                    "request_id": .string("apr_901"),
                    "interaction_kind": .string("permission"),
                    "title": .string("./scripts/package_macos.sh --sign --notarize-dry-run"),
                    "event_id": .string("evt_101"),
                    "group_title": .string("cccc-core"),
                    "tool": .string("shell.exec"),
                ])
            ),
            NeedsYouItem(
                hostId: studioHost,
                groupId: "g_mobile_epic",
                actorId: "architect",
                kind: .waitingReply,
                since: ISO8601DateParser.format(now.addingTimeInterval(-540)),
                summary: "Choose push relay mode for iOS wake-only delivery",
                actionPayload: .object([
                    "source_event_id": .string("evt_102"),
                    "group_title": .string("mobile-companion"),
                    "question": .object([
                        "prompt": .string("Should the host push directly via APNs HTTP/2 using your .p8 key, or route through a self-hosted relay?"),
                        "recommended": .object(["option_id": .string("A")]),
                        "options": .array([
                            .object([
                                "id": .string("A"),
                                "label": .string("Direct APNs HTTP/2"),
                                "consequence": .string("Zero extra servers; wake-only payload leaves host directly."),
                            ]),
                            .object([
                                "id": .string("B"),
                                "label": .string("Self-hosted relay"),
                                "consequence": .string("Easier key rotation across multiple hosts."),
                            ]),
                        ]),
                    ]),
                ])
            ),
            NeedsYouItem(
                hostId: studioHost,
                groupId: "g_web_ui",
                actorId: "design",
                kind: .doneUnread,
                since: ISO8601DateParser.format(now.addingTimeInterval(-2_400)),
                summary: "Compact header motion curve merged and verified on Safari",
                actionPayload: .object([
                    "event_id": .string("evt_103"),
                    "group_title": .string("web-polish"),
                ])
            ),
        ]

        let studioGroups: [GroupNeedsYouCounts] = [
            GroupNeedsYouCounts(
                groupId: "g_cccc_core",
                title: "cccc-core",
                unreadCount: 1,
                runningCount: 3,
                needsYouCount: 1
            ),
            GroupNeedsYouCounts(
                groupId: "g_mobile_epic",
                title: "mobile-companion",
                unreadCount: 1,
                runningCount: 4,
                needsYouCount: 1
            ),
            GroupNeedsYouCounts(
                groupId: "g_web_ui",
                title: "web-polish",
                unreadCount: 1,
                runningCount: 0,
                needsYouCount: 0
            ),
        ]

        let linuxItems: [NeedsYouItem] = [
            NeedsYouItem(
                hostId: linuxHost,
                groupId: "g_ci_runner",
                actorId: "rust-ci",
                kind: .memberError,
                since: ISO8601DateParser.format(now.addingTimeInterval(-820)),
                summary: "musl cross-compile exited 101: missing openssl-sys header",
                actionPayload: .object([
                    "event_id": .string("evt_201"),
                    "group_title": .string("linux-ci"),
                    "error": .string("cargo test --target x86_64-unknown-linux-musl failed while building aws-lc-sys; switch to vendored CMake toolchain?"),
                ])
            ),
            NeedsYouItem(
                hostId: linuxHost,
                groupId: "g_bench",
                actorId: "perf-agent",
                kind: .doneUnread,
                since: ISO8601DateParser.format(now.addingTimeInterval(-3_900)),
                summary: "Ledger tail P99 dropped from 42ms to 11ms across 80 actors",
                actionPayload: .object([
                    "event_id": .string("evt_202"),
                    "group_title": .string("perf-bench"),
                ])
            ),
        ]

        let linuxGroups: [GroupNeedsYouCounts] = [
            GroupNeedsYouCounts(
                groupId: "g_ci_runner",
                title: "linux-ci",
                unreadCount: 1,
                runningCount: 2,
                needsYouCount: 1
            ),
            GroupNeedsYouCounts(
                groupId: "g_bench",
                title: "perf-bench",
                unreadCount: 1,
                runningCount: 0,
                needsYouCount: 0
            ),
        ]

        let summaries: [String: NeedsYouSummary] = [
            studioHost: NeedsYouSummary(
                hostId: studioHost,
                generatedAt: ISO8601DateParser.format(now),
                totalCount: 2,
                items: studioItems,
                groups: studioGroups
            ),
            linuxHost: NeedsYouSummary(
                hostId: linuxHost,
                generatedAt: ISO8601DateParser.format(now),
                totalCount: 1,
                items: linuxItems,
                groups: linuxGroups
            ),
        ]

        let threads: [String: [ThreadMessage]] = [
            "\(studioHost)::g_cccc_core": [
                ThreadMessage(
                    id: "m_1",
                    sender: "foreman",
                    isUser: false,
                    text: "All pre-commit checks passed on aad0ef1d0. Ready for universal binary packaging.",
                    timestamp: ISO8601DateParser.format(now.addingTimeInterval(-420))
                ),
                ThreadMessage(
                    id: "m_2",
                    sender: "release-bot",
                    isUser: false,
                    text: "Requesting approval to execute signing dry-run before cutting build artifact.",
                    timestamp: ISO8601DateParser.format(now.addingTimeInterval(-190))
                ),
            ],
            "\(studioHost)::g_mobile_epic": [
                ThreadMessage(
                    id: "m_3",
                    sender: "architect",
                    isUser: false,
                    text: "Wake-only payload schema is frozen to { host_id, event_kind }. No message text ever touches APNs.",
                    timestamp: ISO8601DateParser.format(now.addingTimeInterval(-780))
                ),
                ThreadMessage(
                    id: "m_4",
                    sender: "architect",
                    isUser: false,
                    text: "Need your call on Direct APNs HTTP/2 vs Self-hosted relay before wiring host config.",
                    timestamp: ISO8601DateParser.format(now.addingTimeInterval(-540))
                ),
            ],
            "\(linuxHost)::g_ci_runner": [
                ThreadMessage(
                    id: "m_5",
                    sender: "rust-ci",
                    isUser: false,
                    text: "musl target failed at aws-lc-sys. Switching container image to zigbuild fixes it cleanly.",
                    timestamp: ISO8601DateParser.format(now.addingTimeInterval(-820))
                ),
            ],
        ]

        return (summaries, threads)
    }
}
