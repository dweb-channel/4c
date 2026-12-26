import Foundation
import Network

/// 基于苹果原生 `NWPathMonitor` 的网络恢复与接口切换（Wi-Fi ↔ 蜂窝）监听器：
/// - 首次启动仅记录基准网络指纹，不触发冗余刷新；
/// - 仅在断网恢复或接口类型切换时触发 800ms 防抖回调，驱动自动重连局域网并冲刷离线队列。
@MainActor
public final class NetworkPathCoordinator {
    private var monitor: NWPathMonitor?
    private let queue = DispatchQueue(label: "io.cccc.companion.network.path")
    private var lastFingerprint: String?
    private var debounceTask: Task<Void, Never>?
    private var onReconnect: (@MainActor () async -> Void)?

    public init() {}

    public func start(onReconnect: @escaping @MainActor () async -> Void) {
        self.onReconnect = onReconnect
        guard monitor == nil else { return }

        let newMonitor = NWPathMonitor()
        newMonitor.pathUpdateHandler = { [weak self] path in
            let isSatisfied = (path.status == .satisfied)
            let fingerprint = Self.fingerprint(for: path)
            Task { @MainActor [weak self] in
                self?.handlePathUpdate(isSatisfied: isSatisfied, fingerprint: fingerprint)
            }
        }
        newMonitor.start(queue: queue)
        monitor = newMonitor
    }

    public func stop() {
        debounceTask?.cancel()
        debounceTask = nil
        monitor?.cancel()
        monitor = nil
        lastFingerprint = nil
    }

    private func handlePathUpdate(isSatisfied: Bool, fingerprint: String) {
        guard let previous = lastFingerprint else {
            lastFingerprint = fingerprint
            return
        }
        guard fingerprint != previous else { return }
        lastFingerprint = fingerprint

        guard isSatisfied else {
            debounceTask?.cancel()
            debounceTask = nil
            return
        }

        debounceTask?.cancel()
        debounceTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(800))
            guard !Task.isCancelled, let self, let callback = self.onReconnect else { return }
            await callback()
        }
    }

    nonisolated private static func fingerprint(for path: NWPath) -> String {
        guard path.status == .satisfied else { return "unsatisfied" }
        var types: [String] = []
        if path.usesInterfaceType(.wifi) { types.append("wifi") }
        if path.usesInterfaceType(.cellular) { types.append("cellular") }
        if path.usesInterfaceType(.wiredEthernet) { types.append("wired") }
        if path.usesInterfaceType(.other) { types.append("other") }
        if types.isEmpty { types.append("satisfied") }
        return types.joined(separator: "+")
    }
}
