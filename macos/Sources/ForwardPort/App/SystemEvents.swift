import AppKit
import Network

// Looked up on 2026-12-25 at developer.apple.com/documentation: `didWakeNotification` and
// `notificationCenter` under appkit/nsworkspace, and network/nwpathmonitor. All exist in macOS
// 15 and none is deprecated.

/// Hands on every wake and every report about the network. `PopoverModel` decides what counts.
@MainActor
final class SystemEvents: NSObject {
    private let monitor = NWPathMonitor()
    private let onWake: () -> Void

    init(onWake: @escaping () -> Void, onNetwork: @escaping @MainActor () -> Void) {
        self.onWake = onWake
        super.init()
        // Only this center has the wake; `NotificationCenter.default` never hears of it.
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(wokeUp), name: NSWorkspace.didWakeNotification, object: nil)
        monitor.pathUpdateHandler = { _ in Task { @MainActor in onNetwork() } }
        monitor.start(queue: .main)
    }

    @objc private func wokeUp(_ notification: Notification) { onWake() }
}
