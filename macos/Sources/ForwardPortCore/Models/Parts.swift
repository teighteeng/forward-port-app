import Foundation

// What the screens are made of. A view only draws these and hands a `Command` back to
// `PopoverModel.perform`.

/// A short text with a sign in front, such as "Connected". The text always says it all; sign
/// and tone only help.
public struct StatusLine: Equatable, Sendable {
    public enum Sign: Sendable {
        case check, warning, cross, waiting, off, key
    }

    public enum Tone: Sendable {
        case good, warning, bad, quiet
    }

    public let text: String
    public let sign: Sign?
    public let tone: Tone

    init(_ text: String, _ sign: Sign?, _ tone: Tone) {
        self.text = text
        self.sign = sign
        self.tone = tone
    }

    static func good(_ text: String) -> Self { Self(text, .check, .good) }
    static func warning(_ text: String) -> Self { Self(text, .warning, .warning) }
    static func bad(_ text: String) -> Self { Self(text, .cross, .bad) }
    static func waiting(_ text: String) -> Self { Self(text, .waiting, .quiet) }
    static func login(_ text: String) -> Self { Self(text, .key, .warning) }
    static func off(_ text: String) -> Self { Self(text, .off, .quiet) }
    static func plain(_ text: String) -> Self { Self(text, nil, .quiet) }
}

/// What a click does.
public enum Command: Equatable, Sendable {
    case send(DaemonAction)
    /// Shows a form for a port or a question.
    case ask(PortForm)
    case copy(String)
    case openInBrowser(URL)
    case showHosts
    case showHost(HostId)
    /// The Tunnels screen, of one host or of all.
    case showTunnels(HostId?)
    case showSystemPorts(Bool)
    /// The fields for a port number in place of a list that may miss ports, and back.
    case showPortFields(Bool)
    case clearFilter
    /// The user has read that another program answers now.
    case acceptProgram(ProgramChange)
    /// Connect to the daemon again.
    case tryAgain
    case dismissNotice
    case openNetworkSettings
    case openSettings
    /// From the settings window, which also says when it fails.
    case change(DaemonAction)
    case openAtLogin(Bool)
    /// The page of System Settings with the apps that open at login.
    case openLoginSettings
    /// Opens the window; `sendNewHost` sends what the user typed there.
    case addHost
    case chooseKeyFile
    case sendNewHost
    /// Brings the window with the open question to the front.
    case showLogin(HostId)
    case showKeyChange(HostId)
    /// With the number of the login.
    case trustHostKey(Int)
    /// Does again what a failed login was for, and closes its window.
    case tryLoginAgain(Int)
    case close(AppWindow)
    /// Stops every tunnel, waits until the daemon says so, then quits.
    case stopAndQuit
    /// Quits and leaves the daemon and its tunnels alone.
    case quitNow
}

extension Command {
    /// Whether a button with this command may be the one that Return presses. What opens a port to
    /// anyone, or trusts a server, takes a click. For a connect see `Choice.opensToAnyone`.
    var mayBeDefault: Bool {
        switch self {
        case .send(.allowAnyone), .send(.expose(_, _, _, .anyone, _)), .trustHostKey: false
        default: true
        }
    }
}

public struct Choice: Equatable, Sendable {
    public let title: String
    /// What VoiceOver reads when the title alone does not say enough.
    public let label: String
    public let command: Command
    /// The one that Return presses, where it may. At most one on a screen, see `ReturnKey`.
    public var isDefault: Bool { asksForReturn && mayBeDefault }
    /// The one rule for every button.
    var mayBeDefault: Bool { !opensToAnyone && command.mayBeDefault }
    fileprivate var asksForReturn: Bool
    /// What it connects also opens a port to anyone, which only the state can tell.
    var opensToAnyone = false
    /// False for a moment in a window that has just changed, see `PopoverModel.pauseSeconds`,
    /// and with `why`.
    public let isEnabled: Bool
    /// Why it is switched off. Shown with it.
    public let why: String?

    /// The one that Escape presses. Where Return says no, the window itself takes Escape.
    public var isCancel: Bool {
        if case .close = command { !isDefault } else { false }
    }

    init(
        _ title: String, label: String? = nil, _ command: Command, isDefault: Bool = false,
        isEnabled: Bool = true, why: String? = nil
    ) {
        self.title = title
        self.label = label ?? title
        self.command = command
        asksForReturn = isDefault
        self.isEnabled = isEnabled && why == nil
        self.why = why
    }
}

extension [Choice] {
    /// Marks the buttons that connect a host whose stopped tunnels open to anyone with it.
    func connectingOpensToAnyone() -> [Choice] {
        map { choice in
            var choice = choice
            switch choice.command {
            case .send(.connect), .tryLoginAgain: choice.opensToAnyone = true
            default: break
            }
            return choice
        }
    }
}

/// With several default buttons in a window SwiftUI presses the first one, which may not be the
/// one the user looks at. So only the first that asks for the key gets it.
struct ReturnKey {
    private var isTaken: Bool

    /// Taken from the start while the user types in a field that has the key.
    init(isTaken: Bool) { self.isTaken = isTaken }

    mutating func take() -> Bool {
        defer { isTaken = true }
        return !isTaken
    }

    mutating func give(to choices: [Choice]) -> [Choice] {
        choices.map { choice in
            var choice = choice
            if choice.isDefault { choice.asksForReturn = take() }
            return choice
        }
    }
}

public enum MenuEntry: Equatable, Sendable {
    /// `isOn` is there when the entry is a setting with a tick.
    case item(title: String, command: Command, isOn: Bool?)
    /// Switched off, with the reason under it.
    case unavailable(title: String, why: String)
    case divider

    static func item(_ title: String, _ command: Command, isOn: Bool? = nil) -> Self {
        .item(title: title, command: command, isOn: isOn)
    }
}

/// Takes the place of a list.
public struct Message: Equatable, Sendable {
    public let title: String
    public internal(set) var text: String
    /// What ssh or a server wrote. Shown as a quote, apart from our own words.
    public internal(set) var sshText: [String]
    public internal(set) var choices: [Choice]

    init(_ title: String, _ text: String, sshText: [String] = [], _ choices: [Choice] = []) {
        self.title = title
        self.text = text
        self.sshText = sshText
        self.choices = choices
    }

    /// Connecting with a button below also opens a port to anyone.
    mutating func warnOfConnecting(_ opens: String) {
        text += " " + opens
        choices = choices.connectingOpensToAnyone()
    }

    public static let sshTextTitle = "ssh says:"
}

/// Above a list, for as long as it is true.
public struct Banner: Equatable, Sendable {
    public let text: String
    public let choice: Choice?

    init(_ text: String, _ choice: Choice? = nil) {
        self.text = text
        self.choice = choice
    }
}

/// "1 tunnel", "2 tunnels".
func count(_ number: Int, _ one: String, _ many: String? = nil) -> String {
    "\(number) \(number == 1 ? one : many ?? one + "s")"
}

extension String {
    var isBlank: Bool { trimmingCharacters(in: .whitespaces).isEmpty }

    /// For a filter field: an empty one matches everything.
    func matches(anyOf values: [String?]) -> Bool {
        let wanted = trimmingCharacters(in: .whitespaces)
        return wanted.isEmpty
            || values.contains { $0?.range(of: wanted, options: .caseInsensitive) != nil }
    }
}

extension RemoteHost {
    /// "deploy@192.0.2.17".
    var login: String {
        guard let target else { return "Settings not read" }
        let port = target.port == 22 ? "" : ", port \(target.port)"
        return "\(target.user)@\(target.address)\(port)"
    }
}

extension ClientKind {
    /// As in "Logging in from the terminal".
    var place: String {
        switch self {
        case .tui: "the terminal"
        case .menuBar: "the menu bar"
        case .command: "a command"
        }
    }
}
