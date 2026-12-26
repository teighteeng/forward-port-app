import Foundation

/// Another program answers behind an open tunnel, and the user was not told yet.
public struct ProgramChange: Hashable, Sendable {
    public let tunnel: TunnelId
    public let program: String?
}

/// Facts about one tunnel. Who can connect and whether something answers never stand in for
/// each other.
extension Tunnel {
    var whoCanConnect: WhoCanConnect? {
        guard case .expose(_, let who) = direction else { return nil }
        return who
    }

    var isForward: Bool { direction == .forward }

    /// No scan has told, or a scan saw it. The first scan right after opening does not count:
    /// it ends within seconds.
    var mayBeOpenToAnyone: Bool {
        switch whoCanConnect {
        case .anyone: true
        case .notConfirmed: status != .checking
        case .nobody, .serverOnly, nil: false
        }
    }

    /// The daemon decides what is a problem. An open port is one in any case, also when a
    /// newer daemon has a word for it that this app does not know.
    var isProblem: Bool { needsLook || mayBeOpenToAnyone }

    /// Everything except a saved tunnel that nobody started. An open port counts whatever the
    /// status says.
    var isActive: Bool { status != .notRunning || (whoCanConnect ?? .nobody) != .nobody }

    var isOpen: Bool { status == .open }

    /// What the tunnel does, for a list. Who can connect comes first: a port that is open to
    /// anyone says so whatever else is going on.
    var statusLine: StatusLine {
        switch whoCanConnect {
        case .anyone: return .warning("Open to anyone")
        case .notConfirmed where status != .checking: return .warning("Not confirmed")
        default: break
        }
        switch status {
        case .opening: return .waiting("Opening")
        case .checking:
            return .waiting(whoCanConnect == .notConfirmed ? "Checking" : "Not open yet")
        case .open:
            switch whoCanConnect {
            case nil: return .good("Listening")
            case .serverOnly: return .good("Server only")
            case .nobody, .notConfirmed, .anyone: return .waiting("Not open yet")
            }
        case .reconnecting: return .waiting("Reconnecting")
        case .closed: return .warning("Closed")
        case .refused: return .bad("Refused")
        case .stopped: return .bad("Stopped")
        case .notRunning: return .off("Not running")
        }
    }

    /// "ruby, was python3".
    var programText: String {
        // Only a tunnel that is open, or being checked, has looked for a program.
        if program == nil, programBefore == nil, status != .open, status != .checking { return "" }
        let name = program ?? "Unknown program"
        return programBefore.map { "\(name.isolated), was \($0.isolated)" } ?? name
    }

    var programChange: ProgramChange? {
        programBefore == nil ? nil : ProgramChange(tunnel: id, program: program)
    }

    /// What other programs use as the address.
    var address: String {
        "localhost:\(isForward ? localPort : serverPort)"
    }
}

/// One tunnel, on the page of its host and on the Tunnels screen. This Mac is on the left, the
/// server on the right, and the arrow points at the program that answers.
public struct TunnelRow: Equatable, Sendable, Identifiable {
    public struct Side: Equatable, Sendable {
        public let address: String
        public let line: StatusLine
    }

    public let id: TunnelId
    public let pointsToServer: Bool
    /// What VoiceOver reads for the arrow.
    public var arrowLabel: String {
        pointsToServer ? "leads to the server" : "is reached from the server"
    }
    public let thisMac: Side
    public let server: Side
    /// Whole sentences below the row.
    public let notice: String?
    public let sshText: [String]
    public let noticeChoices: [Choice]
    /// Missing while the user has to choose in the notice.
    public let main: Choice?
    public let menuLabel: String
    public let menu: [MenuEntry]
    public let isSaved: Bool
    public let save: Choice
    /// Above the row on the Tunnels screen only.
    public let hostName: String
    public let flags: String
    /// Shown in this row when it is about this tunnel.
    public let form: PortForm?

    init(
        _ tunnel: Tunnel, in state: DaemonState, accepted: Set<ProgramChange> = [],
        form: PortForm? = nil, loginItem: LoginItem? = nil, returnKey: inout ReturnKey
    ) {
        let words = TunnelWords(tunnel, in: state, accepted: accepted)
        id = tunnel.id
        hostName = words.host
        pointsToServer = tunnel.isForward
        var name = tunnel.programText
        // The yes below counts for this program, so the row names it.
        if case .closed = tunnel.status, name.isEmpty {
            name = state.shownProgram(on: tunnel.localPort)?.name ?? ""
        }
        let program: StatusLine =
            tunnel.answering == .no ? .warning("No answer") : .plain(name)
        thisMac = Side(
            address: tunnel.isForward ? "localhost:\(tunnel.localPort)" : "\(tunnel.localPort)",
            line: tunnel.isForward ? tunnel.statusLine : program)
        server = Side(
            address: "\(tunnel.serverPort)",
            line: tunnel.isForward ? program : tunnel.statusLine)
        notice = words.notice
        sshText = words.sshText
        noticeChoices = returnKey.give(to: words.choices)
        main = Self.main(tunnel)
        menuLabel = "More for tunnel \(tunnel.localPort)"
        menu = Self.menu(tunnel)
        isSaved = tunnel.saved
        save = Choice(
            tunnel.saved ? "Remove from saved" : "Save tunnel",
            .send(.changeTunnel(tunnel.id, saved: !tunnel.saved)))
        let flags = [
            tunnel.startAtLogin
                ? (loginItem ?? .on == .on
                    ? "starts at login" : "starts when Forward Port first opens") : nil,
            tunnel.autoReconnect ? "reconnects" : nil,
        ].compactMap { $0 }.joined(separator: ", ")
        self.flags = flags.prefix(1).uppercased() + flags.dropFirst()
        self.form = form?.place == .tunnel(tunnel.id) ? form : nil
    }

    private static func main(_ tunnel: Tunnel) -> Choice? {
        func choice(_ verb: String, _ action: DaemonAction) -> Choice {
            Choice(verb, label: "\(verb) tunnel \(tunnel.localPort)", .send(action))
        }
        switch tunnel.status {
        case .closed: return nil
        case .notRunning, .stopped: return choice("Start", .start(tunnel.id))
        case .refused: return choice("Retry", .start(tunnel.id))
        case .checking:
            return Choice(
                "Cancel", label: "Cancel exposing port \(tunnel.localPort)",
                .send(.stop(tunnel.id)))
        case .opening, .open, .reconnecting: return choice("Stop", .stop(tunnel.id))
        }
    }

    private static func menu(_ tunnel: Tunnel) -> [MenuEntry] {
        var menu: [MenuEntry] = [.item("Copy “\(tunnel.address)”", .copy(tunnel.address))]
        if tunnel.isForward, tunnel.isOpen {
            let scheme = [443, 8443].contains(tunnel.serverPort) ? "https" : "http"
            if let url = URL(string: "\(scheme)://\(tunnel.address)") {
                menu.append(.item("Open in Browser", .openInBrowser(url)))
            }
        }
        menu.append(.divider)
        // The main button starts these again, so taking them away needs an entry.
        switch tunnel.status {
        case .stopped, .refused:
            menu.append(
                .item(tunnel.saved ? "Do Not Start Again" : "Remove", .send(.stop(tunnel.id))))
        default: break
        }
        if tunnel.saved {
            menu += [
                .item(
                    "Start at Login",
                    .send(.changeTunnel(tunnel.id, startAtLogin: !tunnel.startAtLogin)),
                    isOn: tunnel.startAtLogin),
                .item(
                    "Reconnect Automatically",
                    .send(.changeTunnel(tunnel.id, autoReconnect: !tunnel.autoReconnect)),
                    isOn: tunnel.autoReconnect),
                .divider,
                .item("Remove from Saved", .send(.changeTunnel(tunnel.id, saved: false))),
            ]
        } else {
            menu.append(.item("Save Tunnel", .send(.changeTunnel(tunnel.id, saved: true))))
        }
        return menu
    }
}

/// The sentences below a tunnel, and what the user can do about them.
struct TunnelWords {
    let host: String
    private(set) var notice: String?
    private(set) var sshText: [String] = []
    private(set) var choices: [Choice] = []

    init(_ tunnel: Tunnel, in state: DaemonState, accepted: Set<ProgramChange>) {
        host = state.host(tunnel.hostId)?.name ?? "the server"
        let user = state.host(tunnel.hostId)?.target?.user
        let port = "port \(tunnel.serverPort) on \(host.isolated)"
        let program = tunnel.program?.isolated ?? "Another program"

        switch tunnel.status {
        case .checking where tunnel.whoCanConnect == .nobody:
            notice = "Checking who could connect to \(port). Nothing is open yet."
        case .checking:
            notice = "The port is open. Checking who can connect."
        case .closed(let reason):
            notice = Self.closed(reason, tunnel, host: host)
            let yes =
                tunnel.program.map { ShownProgram(name: $0) }
                ?? state.shownProgram(on: tunnel.localPort)
            var unsure = false
            if case .cannotTell = reason { unsure = true }
            choices = [
                Choice(
                    unsure ? "Open Anyway" : "Open to Anyone",
                    .send(.allowAnyone(tunnel.id, program: yes))),
                Choice("Keep Closed", .send(.stop(tunnel.id)), isDefault: true),
            ]
        case .refused(let refusal, let text):
            let own = refusal.ownWords(text)
            notice = own ?? refusal.sentence(tunnel, host: host, user: user, in: state)
            sshText = own == nil ? text : []
            if let form = PortForm(refusal, of: tunnel, in: state) {
                let title = tunnel.isForward ? "Choose Local Port…" : "Choose Server Port…"
                choices = [Choice(title, .ask(form))]
            }
        case .open:
            open(tunnel, port: port, program: program, accepted: accepted)
        case .stopped:
            // On a connected host: it was lost, and this one is not opened again.
            if case .connected = state.host(tunnel.hostId)?.connection, !tunnel.autoReconnect {
                notice = "Its connection was lost, and it does not reconnect by itself."
            }
        case .reconnecting where tunnel.needsLook && tunnel.whoCanConnect == .nobody:
            // Only the daemon knows it: a public port stays closed until a scan can tell.
            notice =
                "Forward Port cannot see which program has port \(tunnel.localPort) on this Mac. "
                + "The port is closed until it can."
        case .opening, .reconnecting, .notRunning:
            break
        }

        // A yes here names the program, unless the sentence above already has.
        if case .closed(let reason) = tunnel.status,
            reason != .programChanged || tunnel.program == nil
        {
            let program = tunnel.program ?? state.shownProgram(on: tunnel.localPort)?.name
            notice = notice.map { $0 + Words.leadsTo(program, tunnel.localPort) }
        }

        // It was agreed to when the tunnel was made, and starting it does not ask again.
        let start: String? =
            switch tunnel.status {
            case .stopped, .notRunning: "Starting it"
            case .refused: "Trying again"
            case .opening, .checking, .open, .reconnecting, .closed: nil
            }
        if let start, case .expose(.anyone, _) = tunnel.direction {
            let program = tunnel.program ?? state.shownProgram(on: tunnel.localPort)?.name
            let opens =
                "\(start) opens \(port) to anyone."
                + Words.leadsTo(program, tunnel.localPort)
            notice = [notice, opens].compactMap { $0 }.joined(separator: " ")
        }

        // Whatever the tunnel does, an open port is never left out.
        if tunnel.mayBeOpenToAnyone, tunnel.status != .open {
            let open = "Port \(tunnel.serverPort) on \(host.isolated) may still be open to anyone."
            notice = [notice, open].compactMap { $0 }.joined(separator: " ")
        }
        // Without a name, or without a check now, another program can take the port over unseen.
        if tunnel.mayBeOpenToAnyone,
            tunnel.program == nil ? tunnel.answering != .no : tunnel.answering == .notChecked
        {
            let cannot = tunnel.program == nil ? "cannot see" : "cannot check right now"
            let unseen =
                "Forward Port \(cannot) which program uses port \(tunnel.localPort), so it would "
                + "not notice another one."
            notice = [notice, unseen].compactMap { $0 }.joined(separator: " ")
        }
    }

    private static func closed(_ reason: ClosedReason, _ tunnel: Tunnel, host: String) -> String {
        let port = tunnel.serverPort
        switch reason {
        case .wouldOpenToAnyone:
            return "\(host.isolated) would now open port \(port) to anyone. "
                + "The tunnel stays closed until you choose."
        case .cannotTell(.unclearScan):
            return "The scan cannot tell who could connect to port \(port) on \(host.isolated). "
                + "The tunnel stays closed until you choose."
        case .cannotTell(.noScan):
            return
                "\(host.isolated) cannot be scanned, so Forward Port cannot check who could connect to "
                + "port \(port) there. The tunnel stays closed until you choose."
        case .openedToAnyone:
            return
                "You asked for server only, but \(host.isolated) opened port \(port) to anyone for a "
                + "moment. Forward Port closed it at once."
        case .programChanged where tunnel.program == nil && tunnel.programBefore == nil:
            // After a crash or an update, or at login: no program was ever agreed on, or it is
            // not remembered.
            return "Forward Port does not know which program port \(tunnel.localPort) on this "
                + "Mac is meant for. Port \(port) on \(host.isolated) would be open to anyone, so it stays "
                + "closed until you choose."
        case .programChanged:
            let program = tunnel.program?.isolated ?? "Another program"
            let before = tunnel.programBefore.map { ", in place of \($0.isolated)" } ?? ""
            return "\(program) now uses port \(tunnel.localPort) on this Mac\(before). Port "
                + "\(port) was open to anyone, so Forward Port closed it until you choose."
        }
    }

    private mutating func open(
        _ tunnel: Tunnel, port: String, program: String, accepted: Set<ProgramChange>
    ) {
        let name = tunnel.program?.isolated ?? "The program"
        guard case .expose(let askedFor, let who) = tunnel.direction else {
            if tunnel.answering == .no {
                notice =
                    "Nothing answers on port \(tunnel.serverPort) of the server. \(name) may "
                    + "have stopped. The tunnel is still open."
            } else {
                changed(tunnel, program, "port \(tunnel.serverPort) of \(host.isolated)", accepted)
            }
            return
        }
        let unsure = "Treat it as open to anyone."
        let stopped = "\(name) has stopped on this Mac"
        switch (who, tunnel.answering) {
        case (.anyone, .no):
            notice = "\(stopped), but \(port) is still open to anyone."
        case (.notConfirmed, .no):
            notice = "\(stopped), but \(port) is still open. \(unsure)"
        case (.notConfirmed, _):
            notice =
                askedFor == .anyone
                ? "You opened port \(tunnel.serverPort) although the scan cannot tell who can "
                    + "connect. \(unsure)"
                : "The scan cannot tell who can connect to \(port). \(unsure)"
        case (.nobody, .no), (.serverOnly, .no):
            notice =
                "\(stopped). The tunnel is still open, but nothing answers on port "
                + "\(tunnel.localPort)."
        case (.anyone, _) where askedFor == .serverOnly:
            notice = "You asked for server only, but \(port) is open to anyone."
        case (.serverOnly, _) where askedFor == .anyone:
            notice =
                "You asked for anyone, but \(host.isolated) keeps port \(tunnel.serverPort) to programs "
                + "on the server itself. Its GatewayPorts setting decides this. The tunnel works."
        default: break
        }
        if who == .notConfirmed {
            choices = [Choice("Check Again", .send(.scan(tunnel.hostId)))]
        }
        if notice == nil {
            changed(tunnel, program, "port \(tunnel.localPort) of this Mac", accepted)
        }
    }

    private mutating func changed(
        _ tunnel: Tunnel, _ program: String, _ port: String, _ accepted: Set<ProgramChange>
    ) {
        guard let change = tunnel.programChange, let before = tunnel.programBefore,
            !accepted.contains(change)
        else { return }
        let when = tunnel.isForward ? "forwarded" : "exposed"
        notice = "\(program) now answers on \(port). It was \(before.isolated) when you \(when) it."
        choices = [Choice("OK", .acceptProgram(change))]
    }
}

extension Refusal {
    /// `tunnel` has the ports that were asked for.
    func sentence(_ tunnel: Tunnel, host: String, user: String?, in state: DaemonState) -> String {
        sentence(
            localPort: tunnel.localPort, serverPort: tunnel.serverPort, host: host, user: user,
            in: state)
    }

    func sentence(
        localPort: UInt16, serverPort: UInt16, host: String, user: String?, in state: DaemonState
    ) -> String {
        func free(_ port: UInt16?) -> String { port.map { " \($0) is free." } ?? "" }
        switch self {
        case .localPortTaken(let user, let freePort):
            return "Port \(localPort) on this Mac is used by \(user.name(in: state))."
                + free(freePort)
        case .localPortNeedsAdmin(let freePort):
            return "Ports below 1024 need an administrator on this Mac." + free(freePort)
        case .serverPortTaken(let user):
            return
                "Port \(serverPort) on \(host.isolated) is already used by \(user.name(in: state))."
        case .serverPortNeedsRoot:
            let login = user.map { " You are logged in as \($0.isolated)." } ?? ""
            return "Ports below 1024 on \(host.isolated) need a root login.\(login)"
        case .serverSaidNo:
            return
                "\(host.isolated) refused port \(serverPort) and gave no reason. Reverse tunnels are "
                + "probably turned off there."
        case .other:
            return "The tunnel could not open."
        }
    }
}

extension PortUser {
    func name(in state: DaemonState) -> String {
        switch self {
        case .program(let name): return name?.isolated ?? "another program"
        case .tunnel(let id):
            let host = state.tunnels.first { $0.id == id }.flatMap { state.host($0.hostId) }
            return host.map { "the tunnel to \($0.name.isolated)" } ?? "another tunnel"
        }
    }
}
