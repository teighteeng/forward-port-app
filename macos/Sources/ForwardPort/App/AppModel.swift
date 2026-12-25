import AppKit
import Combine
import ForwardPortCore

/// Carries out what `PopoverModel` decides, and hands it what happens. Nothing here words or
/// decides anything itself.
@MainActor
final class AppModel: ObservableObject {
    @Published var popover = PopoverModel() {
        didSet {
            if popover.menuBar != oldValue.menuBar { status = popover.menuBar.status }
        }
    }
    /// The icon. The Mac check may pick another one, until the next change.
    @Published var status = MenuBarStatus.idle {
        didSet { onIconChange() }
    }
    @Published private(set) var checkDone = false
    @Published private(set) var checkMessage = MacCheck.waiting

    var onIconChange: () -> Void = {}
    /// After everything that can open or close a window.
    var onChange: () -> Void = {}
    var bringToFront: (AppWindow) -> Void = { _ in }

    let samples: [SampleData.Sample]
    let sampleLogins: [SampleData.Sample]
    private let sampleData: SampleData
    private var client: DaemonClient?

    init() {
        let resources = Bundle.main.resourceURL ?? Bundle.main.bundleURL
        sampleData = SampleData(folder: SampleData.folder(resources: resources))
        samples = sampleData.samples
        sampleLogins = sampleData.logins
    }

    /// Tooltip, and what VoiceOver reads.
    var iconLabel: String {
        let item = popover.menuBar
        return item.status == status ? item.label : status.label
    }

    // MARK: the daemon

    /// Starts the daemon if none runs.
    func connect() {
        client?.close()
        let environment = ProcessInfo.processInfo.environment
        let client = DaemonClient(
            place: DaemonPlace(
                app: Bundle.main.bundleURL, home: environment["HOME"] ?? NSHomeDirectory()),
            build: Self.build.flatMap(UInt64.init) ?? 0,
            environment: environment)
        self.client = client
        Task { [weak self] in
            for await event in client.events {
                // A client that was replaced has nothing to say any more.
                guard let self, self.client === client else { return }
                self.carryOut(self.popover.handle(event))
            }
        }
        client.open()
    }

    func popoverChanged(isShown: Bool) {
        carryOut(popover.popover(isShown: isShown))
    }

    func perform(_ command: Command) {
        carryOut(popover.perform(command))
    }

    func confirmForm() {
        carryOut(popover.confirmForm())
    }

    func forwardByNumber() {
        carryOut(popover.forwardByNumber())
    }

    /// `typed` comes from the window's own field and is kept nowhere.
    func answer(_ login: Int, _ typed: Secret) {
        carryOut(popover.answer(login, typed))
    }

    func close(_ window: AppWindow) {
        carryOut(popover.close(window))
    }

    private func carryOut(_ effects: [PopoverModel.Effect]) {
        // First, so that a window is there when an effect brings it to the front.
        onChange()
        for effect in effects {
            switch effect {
            case .send(let action):
                popover.sent(action, id: client?.send(action))
            case .answer(let prompt, let answer):
                client?.answer(prompt, answer)
            case .copy(let text):
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
            case .openInBrowser(let url):
                NSWorkspace.shared.open(url)
            case .connectAgain:
                connect()
            case .openNetworkSettings:
                let page = "com.apple.preference.security?Privacy_LocalNetwork"
                if let url = URL(string: "x-apple.systempreferences:\(page)") {
                    NSWorkspace.shared.open(url)
                }
            case .bringToFront(let window):
                bringToFront(window)
            case .startQuitTimer(let attempt):
                after(PopoverModel.quitSeconds) { $0.quitTimeIsUp(attempt) }
            case .startPause(let question):
                after(PopoverModel.pauseSeconds) { $0.pauseIsOver(question) }
            case .quit:
                NSApplication.shared.terminate(nil)
            case .addHost:
                break  // Its window comes later (M4b). Until then no screen offers it.
            }
        }
        // And again: an action that could not be sent changes what a window says.
        if !effects.isEmpty { onChange() }
    }

    private func after(_ seconds: Int, _ change: @escaping (inout PopoverModel) -> Void) {
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard let self else { return }
            change(&self.popover)
            self.onChange()
        }
    }

    // MARK: sample data

    func show(_ sample: SampleData.Sample) {
        guard let state = sampleData.state(of: sample) else { return }
        client?.close()
        client = nil
        carryOut(
            popover.show(state, sample: sample.title, prompt: sampleData.prompt(of: sample)))
    }

    func leaveSample() {
        popover.leaveSample()
        onChange()
        connect()
    }

    // MARK: the rest

    private static var build: String? {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String
    }

    /// The user's own Quit, which may ask first.
    func quit() {
        carryOut(popover.quit())
    }

    func runMacCheck() {
        do {
            try MacCheck.run(
                folder: MacCheck.folder(
                    home: NSHomeDirectory(),
                    bundleID: Bundle.main.bundleIdentifier ?? "unknown"),
                build: Self.build ?? "unknown",
                environment: ProcessInfo.processInfo.environment)
            checkDone = true
            checkMessage = MacCheck.finished
        } catch {
            checkMessage = MacCheck.failed(error)
        }
    }
}
