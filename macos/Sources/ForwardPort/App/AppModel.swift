import AppKit
import Combine
import ForwardPortCore

@MainActor
final class AppModel: ObservableObject {
    @Published var status = MenuBarStatus.idle {
        didSet { onStatusChange(status) }
    }
    @Published private(set) var checkDone = false
    @Published private(set) var checkMessage = MacCheck.waiting

    var onStatusChange: (MenuBarStatus) -> Void = { _ in }

    func quit() {
        NSApplication.shared.terminate(nil)
    }

    func runMacCheck() {
        let bundle = Bundle.main
        let build = bundle.object(forInfoDictionaryKey: "CFBundleVersion") as? String
        do {
            try MacCheck.run(
                folder: MacCheck.folder(
                    home: NSHomeDirectory(), bundleID: bundle.bundleIdentifier ?? "unknown"),
                build: build ?? "unknown",
                environment: ProcessInfo.processInfo.environment)
            checkDone = true
            checkMessage = MacCheck.finished
        } catch {
            checkMessage = MacCheck.failed(error)
        }
    }
}
