/// What goes on in the settings while their window is open. The values are not in here: they
/// are the daemon's.
struct SettingsStep: Equatable, Sendable {
    /// Sent from this window and not answered yet.
    var asked: [DaemonAction] = []
    var problem: Notice?
    var loginProblem: Notice?
}

/// The settings: what the daemon says, and what macOS says about opening at login.
public struct SettingsWindow: Equatable, Sendable {
    public static let title = "Settings"

    public struct Switch: Equatable, Sendable {
        public let title: String
        public let note: String
        public let isOn: Bool
        /// False while a change is on its way.
        public let isEnabled: Bool
    }

    public struct ScanTime: Equatable, Sendable, Identifiable {
        public let seconds: Int
        public let title: String

        public var id: Int { seconds }

        init(_ seconds: Int) {
            self.seconds = seconds
            title =
                seconds % 60 == 0 && seconds > 0
                ? (seconds == 60 ? "Every minute" : "Every \(seconds / 60) minutes")
                : (seconds == 1 ? "Every second" : "Every \(seconds) seconds")
        }
    }

    public struct Hidden: Equatable, Sendable, Identifiable {
        public let id: HostId
        public let name: String
        public let show: Choice
    }

    /// The part that the daemon holds.
    public struct Daemon: Equatable, Sendable {
        public static let scanTitle = "Scan for ports"
        public static let hiddenTitle = "Hidden hosts"
        public static let noneHidden = "None. You can hide a host from the menu on its page."

        /// Why the two settings are the defaults.
        public let fileWarning: String?
        public let scanTimes: [ScanTime]
        public let scanEvery: Int
        public let canChangeScan: Bool
        public let reconnect: Switch
        public let hidden: [Hidden]
        /// In place of the hidden hosts when there are none.
        public let noHidden: String
        /// Goes in a field that scrolls.
        public var isLong: Bool { hidden.count > 6 }
    }

    public let login: Switch
    /// Below the switch, with a warning sign: why it does not do what it says.
    public let loginWarning: String?
    public let loginChoice: Choice?
    public let loginProblem: Notice?
    /// Missing without a connection.
    public let daemon: Daemon?
    public static let noDaemon =
        "Forward Port is not connected to its background program, so the other settings cannot be "
        + "shown."
    /// Why the last change was not made.
    public let problem: Notice?

    init(
        _ state: DaemonState?, loginItem: LoginItem?, step: SettingsStep,
        pending: [DaemonAction]
    ) {
        login = Switch(
            title: "Open Forward Port at login",
            note: "Saved tunnels marked “Start at Login” start with it.",
            isOn: loginItem == .on, isEnabled: loginItem != nil)
        loginProblem = step.loginProblem
        problem = step.problem

        let waiting = state?.tunnels.filter(\.startAtLogin).count ?? 0
        switch loginItem {
        case .needsApproval:
            loginWarning =
                "macOS does not let Forward Port open at login yet. Turn it on in System "
                + "Settings, under Login Items."
            loginChoice = LoginItem.systemSettings
        case .off where waiting > 0:
            loginWarning =
                "\(count(waiting, "saved tunnel")) \(waiting == 1 ? "is" : "are") set to start at "
                + "login. With this off, \(waiting == 1 ? "it starts" : "they start") when you "
                + "first open Forward Port after a restart."
            loginChoice = nil
        case .on, .off, nil: (loginWarning, loginChoice) = (nil, nil)
        }

        daemon = state.map { state in
            // A change on its way shows at once. When it fails, it is no longer pending, and the
            // daemon's own value is back.
            var newScan: Int?
            var newReconnect: Bool?
            for case .changeSettings(let scan, let reconnect) in pending {
                newScan = scan ?? newScan
                newReconnect = reconnect ?? newReconnect
            }
            let scan = newScan ?? state.settings.scanEverySeconds
            let times = Set([5, 10, 30, 60, state.settings.scanEverySeconds, scan])
            // A file from a newer build is never written over.
            let isLocked = state.settingsFileProblem == .needsNewerBuild
            return Daemon(
                fileWarning: state.settingsFileProblem?.settingsSentence,
                scanTimes: times.sorted().map(ScanTime.init), scanEvery: scan,
                canChangeScan: newScan == nil && !isLocked,
                reconnect: Switch(
                    title: "Reconnect dropped tunnels",
                    note: "Used for new tunnels. A saved tunnel can have its own setting.",
                    isOn: newReconnect ?? state.settings.autoReconnect,
                    isEnabled: newReconnect == nil && !isLocked),
                hidden: state.hosts.filter(\.hidden).map { host in
                    let show = DaemonAction.hideHost(host.id, hidden: false)
                    return Hidden(
                        id: host.id, name: host.name,
                        show: Choice(
                            "Show", label: "Show \(host.name.isolated) in the list", .change(show),
                            isEnabled: !pending.contains(show)))
                },
                noHidden: state.hostsFileProblem?.hostsSentence ?? Daemon.noneHidden)
        }
    }

    public func setScan(_ seconds: Int) -> Command {
        .change(.changeSettings(scanEverySeconds: seconds))
    }

    public func setReconnect(_ isOn: Bool) -> Command {
        .change(.changeSettings(autoReconnect: isOn))
    }
}

extension PopoverModel {
    public var settingsWindow: SettingsWindow? {
        settings.map {
            SettingsWindow(state, loginItem: loginItem, step: $0, pending: Array(pending.values))
        }
    }

    public mutating func openSettings() -> [Effect] {
        if settings == nil { settings = SettingsStep() }
        return (sample == nil ? [.readLoginItem] : []) + [.bringToFront(.settings)]
    }

    /// An action from the settings window, where a failure is told too.
    mutating func change(_ action: DaemonAction) -> [Effect] {
        settings?.problem = nil
        guard sample == nil else {
            settings?.problem = .sampleOnly
            return []
        }
        guard !isPending(action) else { return [] }
        settings?.asked.append(action)
        return [.send(action)]
    }
}
