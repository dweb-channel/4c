import Foundation

/// 冲刷离线幂等队列后的单次汇总结果。
public struct QueueFlushReport: Sendable, Equatable {
    public let deliveredKeys: [String]
    public let retriedKeys: [String]
    public let failedKeys: [String]
    public let remainingCount: Int

    public init(
        deliveredKeys: [String],
        retriedKeys: [String],
        failedKeys: [String],
        remainingCount: Int
    ) {
        self.deliveredKeys = deliveredKeys
        self.retriedKeys = retriedKeys
        self.failedKeys = failedKeys
        self.remainingCount = remainingCount
    }
}

/// 磁盘持久化的离线幂等操作队列。
///
/// 关键保障：
/// - 每条操作携带全局唯一 `idempotencyKey`，重复入队自动幂等去重；
/// - 单条操作因网络离线/超时失败时保留并等待下次自动重放；
/// - 某 Host 不可达不会阻塞队列中其他 Host 的操作投递；
/// - 不可重试错误（如设备已撤销、权限不足）标记为 `.failed` 供用户查看或手动移除。
public actor OfflineActionQueue {
    private let fileURL: URL
    private let encoder: JSONEncoder
    private let decoder: JSONDecoder
    private var actions: [OfflineAction]

    public init(directoryURL: URL? = nil) {
        let base = directoryURL ?? CompanionAppGroup.sharedDirectoryURL()
        self.fileURL = base.appendingPathComponent("offline_action_queue.json")
        self.encoder = JSONEncoder()
        self.encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        self.encoder.dateEncodingStrategy = .iso8601
        self.decoder = JSONDecoder()
        self.decoder.dateDecodingStrategy = .iso8601

        if let data = try? Data(contentsOf: fileURL),
           let loaded = try? decoder.decode([OfflineAction].self, from: data)
        {
            self.actions = loaded
        } else {
            self.actions = []
        }
    }

    public func pendingActions() -> [OfflineAction] {
        actions
    }

    public func enqueue(_ action: OfflineAction) -> [OfflineAction] {
        if actions.contains(where: { $0.idempotencyKey == action.idempotencyKey }) {
            return actions
        }
        actions.append(action)
        persist()
        return actions
    }

    public func remove(idempotencyKey: String) -> [OfflineAction] {
        actions.removeAll { $0.idempotencyKey == idempotencyKey }
        persist()
        return actions
    }

    public func removeAll(forHostId hostId: String) -> [OfflineAction] {
        actions.removeAll { $0.hostId == hostId }
        persist()
        return actions
    }

    /// 依次冲刷所有待发送动作；不同 Host 彼此隔离，同一 Host 保持 FIFO 顺序。
    public func flush(
        hostsById: [String: HostRecord],
        executor: @Sendable (OfflineAction, HostRecord) async throws -> IdempotentActionReceipt
    ) async -> QueueFlushReport {
        var delivered: [String] = []
        var retried: [String] = []
        var failed: [String] = []
        var blockedHosts: Set<String> = []

        var index = 0
        while index < actions.count {
            var current = actions[index]
            if current.status == .failed {
                index += 1
                continue
            }
            if blockedHosts.contains(current.hostId) {
                retried.append(current.idempotencyKey)
                index += 1
                continue
            }
            guard let host = hostsById[current.hostId] else {
                current.status = .failed
                current.lastError = "Host is no longer paired."
                actions[index] = current
                failed.append(current.idempotencyKey)
                index += 1
                continue
            }
            if host.isRevoked {
                current.status = .failed
                current.lastError = ClientCoreError.unauthorizedRevoked.localizedDescription
                actions[index] = current
                failed.append(current.idempotencyKey)
                index += 1
                continue
            }

            current.status = .sending
            current.attemptCount += 1
            actions[index] = current

            do {
                _ = try await executor(current, host)
                actions.remove(at: index)
                delivered.append(current.idempotencyKey)
            } catch let error as ClientCoreError {
                if error.isRetryableOffline {
                    current.status = .pending
                    current.lastError = error.localizedDescription
                    actions[index] = current
                    blockedHosts.insert(current.hostId)
                    retried.append(current.idempotencyKey)
                } else {
                    current.status = .failed
                    current.lastError = error.localizedDescription
                    actions[index] = current
                    failed.append(current.idempotencyKey)
                }
                index += 1
            } catch {
                current.status = .pending
                current.lastError = error.localizedDescription
                actions[index] = current
                blockedHosts.insert(current.hostId)
                retried.append(current.idempotencyKey)
                index += 1
            }
        }

        persist()
        return QueueFlushReport(
            deliveredKeys: delivered,
            retriedKeys: retried,
            failedKeys: failed,
            remainingCount: actions.count
        )
    }

    private func persist() {
        do {
            try FileManager.default.createDirectory(
                at: fileURL.deletingLastPathComponent(),
                withIntermediateDirectories: true
            )
            let data = try encoder.encode(actions)
            try data.write(to: fileURL, options: [.atomic])
        } catch {
            // 磁盘写入失败时不抛出崩溃，保持内存队列可用
        }
    }
}
