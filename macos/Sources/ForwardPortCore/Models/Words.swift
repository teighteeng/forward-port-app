// Sentences about the daemon itself, and about actions that did not work.

extension Link {
    /// In place of every list for as long as there is no state to show.
    public var message: Message {
        let again = [Choice("Try Again", .tryAgain, isDefault: true)]
        let install = "Run macos/fwd-install-app"
        switch self {
        case .starting, .connected:
            return Message("Starting", "Forward Port is starting its background program.")
        case .waitingToTakeOver:
            return Message(
                "Waiting for a login to end",
                "An older version is still running, and a login is open in it. This one takes "
                    + "over when that login is done.")
        case .reconnecting(.lost):
            return Message(
                "Connection lost",
                "Forward Port lost its background program and is trying again. Until then it "
                    + "cannot tell what your tunnels do.")
        case .reconnecting(.handover):
            return Message(
                "Changing to a newer version",
                "Your list shows again in a few seconds.")
        case .updateNeeded(.appIsOlder):
            return Message(
                "Update needed",
                "A newer version of Forward Port is running, and this app is too old to talk to "
                    + "it. \(install) to update the app.", again)
        case .updateNeeded(.daemonIsOlder):
            return Message(
                "Update needed",
                "The background program is older than this app and cannot be replaced. "
                    + "\(install), then open the app again.", again)
        case .updateNeeded(.unreadable):
            return Message(
                "Update needed",
                "The app and its background program do not understand each other, so your tunnels "
                    + "cannot be shown. They may still be open. \(install) to update both.",
                again)
        case .failed(.cannotStart(let code)):
            return Message(
                "Cannot start",
                "The background program could not be started (error \(code)). \(install) to "
                    + "install the app again.", again)
        case .failed(.didNotStart(let text)):
            return Message(
                "Cannot start", "The background program ended at once.",
                sshText: text.split(whereSeparator: \.isNewline).map(String.init), again)
        case .failed(.noAnswer):
            return Message(
                "No answer",
                "The background program does not answer, so your tunnels cannot be shown. They "
                    + "may still be open.", again)
        case .failed(.cannotConnect(let code)):
            return Message(
                "Cannot connect",
                "The app cannot talk to its background program (error \(code)).", again)
        case .failed(.keepsEnding):
            return Message(
                "The background program keeps ending",
                "It was started several times and ended soon after each time. Its log is in "
                    + "~/.local/state/\(DaemonPlace.name)/log.", again)
        case .failed(.stateTooLong):
            return Message(
                "Too much to show",
                "The list of hosts, ports and tunnels is too long to send. Your tunnels may "
                    + "still be open. Fewer connected hosts make it shorter.", again)
        }
    }
}

/// What to tell the user after a reply that is no form and that no list shows.
public struct Notice: Equatable, Sendable {
    public static let dismissLabel = "Dismiss"

    public let text: String
    public let sshText: [String]
    /// The field it is about, in a form that adds a host or changes settings.
    public let field: HostField?

    init(_ text: String, sshText: [String] = [], field: HostField? = nil) {
        self.text = text
        self.sshText = sshText
        self.field = field
    }

    static let connectionLost = Notice(
        "The connection to the background program ended before this was done.")
    static let sampleOnly = Notice("This is sample data, so nothing was sent.")

    /// `nil` when the state shows the problem itself.
    init?(_ error: ActionError, sshText: [String], to action: DaemonAction, in state: DaemonState) {
        switch error {
        case .refused(let refusal, nil):
            if let own = refusal.ownWords(sshText) {
                self.init(own)
                return
            }
            guard let ports = action.ports else { return nil }
            let host = state.host(ports.host)
            self.init(
                refusal.sentence(
                    localPort: ports.local, serverPort: ports.server,
                    host: host?.name ?? "the server", user: host?.target?.user, in: state),
                sshText: sshText)
        case .closed(.programChanged, let id):
            var local = action.ports?.local
            if let id { local = state.tunnels.first { $0.id == id }?.localPort }
            guard let local else { return nil }
            self.init(
                "The program on port \(local) of this Mac is not the same any more. Nothing was "
                    + "opened.")
        case .closed(_, nil):
            self.init("The server would open the port to anyone. Nothing is open.")
        case .refused(let refusal, let id?):
            // The row of a refused tunnel says it itself.
            guard let tunnel = state.tunnels.first(where: { $0.id == id }) else { return nil }
            if case .refused = tunnel.status { return nil }
            if let own = refusal.ownWords(sshText) {
                self.init(own)
                return
            }
            var (local, server) = (tunnel.localPort, tunnel.serverPort)
            if case .changePort(_, let typed) = action {
                if tunnel.isForward { local = typed } else { server = typed }
            }
            let host = state.host(tunnel.hostId)
            self.init(
                refusal.sentence(
                    localPort: local, serverPort: server, host: host?.name ?? "the server",
                    user: host?.target?.user, in: state),
                sshText: sshText)
        case .closed, .notConnected, .loginCancelled, .needsLogin:
            return nil
        case .loginElsewhere(_, let client):
            self.init("A login to this host is already open in \(client.place).")
        // The host is in the list, whatever the daemon could not find.
        case .notFound where action.hides(in: state) != nil, .notPossible:
            switch action {
            case .changeSettings:
                self.init("That setting cannot be changed right now, so it stays as it was.")
            case .addHost: self.init("The host cannot be added right now.")
            // With a `Match exec` in the config the app does not know the way of most hosts, so
            // it cannot switch this off beforehand.
            case .removeHost: self.init("Another host may connect through it.")
            default:
                self.init(
                    action.hides(in: state).map {
                        "\($0.name.isolated) cannot be \($0.hidden ? "shown" : "hidden") right now."
                    } ?? "That is not possible right now.")
            }
        case .notFound:
            self.init("That is no longer in the list.")
        case .cannotSave where action.fileProblem(in: state) != nil:
            self.init("Nothing was done. " + action.fileProblem(in: state)!)
        case .cannotSave:
            self.init(
                "Nothing was done, because Forward Port cannot write to its folder "
                    + "~/.local/state/\(DaemonPlace.name).")
        case .other:
            self.init("That did not work.", sshText: sshText)
        case .invalidValue(let field, let problem):
            self.init(field, problem)
        }
    }

    init(_ field: HostField, _ problem: ValueProblem) {
        self.init(Self.sentence(field, problem), field: field)
    }

    private static func sentence(_ field: HostField, _ problem: ValueProblem) -> String {
        let name =
            switch field {
            case .name: "name"
            case .address: "address"
            case .port: "port"
            case .user: "user"
            case .keyFile: "key file"
            case .jumpHost: "host to connect through"
            case .scanEverySeconds: "time between scans"
            }
        return switch (field, problem) {
        case (.port, _): PortForm.wrongPort
        case (.address, .empty): "Type an address."
        case (_, .empty): "Type a \(name)."
        case (_, .taken): "Another host already has this \(name)."
        case (.keyFile, .notFound): "There is no such file."
        case (_, .notFound): "There is no host with this name."
        case (_, .notAllowed): "This \(name) is not allowed."
        }
    }
}

extension DaemonState {
    /// The daemon opens the stopped tunnels of a host when the user connects it, and does not ask
    /// again for one that was agreed to for anyone. So whatever connects says it first.
    func connectingOpensToAnyone(_ id: HostId, _ connecting: String) -> String? {
        guard let host = host(id) else { return nil }
        if case .connected = host.connection { return nil }
        let open = tunnels(of: id).filter { tunnel in
            guard tunnel.status == .stopped, case .expose(.anyone, _) = tunnel.direction else {
                return false
            }
            return true
        }
        guard let first = open.first else { return nil }
        func program(_ tunnel: Tunnel) -> String? {
            tunnel.program ?? shownProgram(on: tunnel.localPort)?.name
        }
        let what = open.count == 1 ? "port \(first.serverPort)" : "\(open.count) ports"
        var behind = Words.leadsTo(program(first), first.localPort)
        if open.count > 1 {
            let named = open.compactMap { tunnel in
                program(tunnel).map { "\($0.isolated) on port \(tunnel.localPort)" }
            }
            behind =
                named.isEmpty
                ? "" : " Behind them on this Mac: \(named.joined(separator: ", "))."
        }
        return "\(connecting) opens \(what) on \(host.name.isolated) to anyone.\(behind)"
    }
}

extension Refusal {
    /// The daemon's own sentence where ssh's words go, about a port that it did not open because
    /// no scan could tell which program has the local one. Not to be shown as a quote of ssh.
    func ownWords(_ sshText: [String]) -> String? {
        let start =
            "This machine could not be scanned, so Forward Port cannot tell which "
            + "program has port"
        guard self == .other, sshText.count == 1, sshText[0].hasPrefix(start) else { return nil }
        return "This Mac" + sshText[0].dropFirst("This machine".count)
    }
}

extension String {
    /// For a name, or other text of a server or the config, inside one of our sentences: it keeps
    /// its own direction, so that a right-to-left one does not reorder the sentence.
    var isolated: String { "\u{2068}\(self)\u{2069}" }
}

enum Words {
    /// Said by every question that opens a port to anyone, when the program is known.
    static func leadsTo(_ program: String?, _ port: UInt16) -> String {
        program.map { " It leads to \($0.isolated) on port \(port) on this Mac." } ?? ""
    }

    static func touch(_ key: String) -> String {
        "Touch your security key. ssh is waiting for it: \(key.isolated)"
    }
}

/// The banners of the host list. The terminal version says nearly the same.
extension FileProblem {
    private static let update = "Run macos/fwd-install-app to update this app."

    var hostsSentence: String {
        let what = "so added hosts are not listed and hidden hosts show again."
        return switch self {
        case .needsNewerBuild:
            "Your list of added hosts is from a newer version of Forward Port, \(what) It is "
                + "safe. \(Self.update)"
        case .damaged:
            "The file hosts.json in the state folder of Forward Port cannot be read, so the hosts "
                + "you added are not listed and hidden hosts show again. It is left as it is."
        }
    }

    /// Beside a host control that is switched off because of it.
    var hostsReason: String {
        switch self {
        case .needsNewerBuild: "The list of added hosts is from a newer version."
        case .damaged: "The file hosts.json cannot be read."
        }
    }

    /// The daemon only ever says damaged.
    static let savedSentence =
        "The file saved.json in the state folder of Forward Port could not be read, so the "
        + "tunnels saved in it are not listed. A copy of it is kept when you save one."

    static let savedTunnelsAreNewer =
        "Your saved tunnels are from a newer version of Forward Port, so they are not listed. "
        + "They are safe. \(update)"

    var settingsSentence: String {
        let what = "so Forward Port uses its default settings."
        return switch self {
        case .needsNewerBuild:
            "Your settings are from a newer version of Forward Port, \(what) They are safe. "
                + Self.update
        case .damaged:
            "The file settings.json in the state folder of Forward Port could not be read, "
                + "\(what) A copy of it is kept when you change one."
        }
    }
}

extension DaemonAction {
    /// Why the file that this action writes cannot be written, when the daemon has said so.
    fileprivate func fileProblem(in state: DaemonState) -> String? {
        switch self {
        case .addHost, .removeHost, .hideHost: state.hostsFileProblem?.hostsSentence
        case .changeSettings:
            state.settingsFileProblem == .needsNewerBuild
                ? state.settingsFileProblem?.settingsSentence : nil
        case .start, .stop, .allowAnyone, .changePort, .changeTunnel:
            state.warnings.contains(.savedTunnelsNeedNewerBuild)
                ? FileProblem.savedTunnelsAreNewer : nil
        default: nil
        }
    }

    /// The host that is to be hidden or shown.
    fileprivate func hides(in state: DaemonState) -> RemoteHost? {
        guard case .hideHost(let host, _) = self else { return nil }
        return state.host(host)
    }

    fileprivate var ports: (host: HostId, local: UInt16, server: UInt16)? {
        switch self {
        case .forward(let host, let server, let local): (host, local, server)
        case .expose(let host, let local, let server, _, _): (host, local, server)
        default: nil
        }
    }
}
