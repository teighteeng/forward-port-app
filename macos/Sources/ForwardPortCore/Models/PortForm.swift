import Foundation

/// A question below a port or a tunnel: which port, or whether to open one to anyone.
public struct PortForm: Equatable, Sendable {
    /// The row it belongs to.
    public enum Place: Equatable, Sendable {
        case serverPort(HostId, UInt16)
        case localPort(HostId, UInt16)
        case tunnel(TunnelId)
    }

    public let place: Place
    public let text: String
    /// With a warning sign.
    public let isWarning: Bool
    /// "Local port", with the number to start with. Missing when it is only a question.
    public let field: Field?
    public let confirm: String
    /// False when Return must press Cancel, because the other button opens a port to anyone.
    public let confirmIsDefault: Bool

    public struct Field: Equatable, Sendable {
        public let label: String
        public let value: String
    }

    public static let cancel = "Cancel"
    public static let wrongPort = "Type a port number from 1 to 65535."

    /// Sent with the typed port in place of its own.
    private let action: DaemonAction
    private let about: About

    /// What the question is about, as it was when the user read it.
    private enum About: Equatable, Sendable {
        case thisMac(UInt16, ShownProgram?)
        case server(HostId, UInt16, program: String?)
        /// With the program that the question names, when the tunnel itself has none.
        case tunnel(Tunnel, named: String?)
    }

    /// Why the question does not fit this state any more. A yes must never mean another program
    /// or another tunnel than the one on the screen.
    func outdated(in state: DaemonState) -> String? {
        func otherProgram(_ port: UInt16, of machine: String) -> String {
            "The program on port \(port) of \(machine) is not the same any more, so the question "
                + "was closed. Nothing was opened."
        }
        switch about {
        case .thisMac(let port, let program):
            guard case .done(_, let ports, _, let mayMiss) = state.localScan else { return nil }
            var now: [ShownProgram?] = ports.filter { $0.port == port && $0.notReached != true }
                .map { ShownProgram(name: $0.program) }
            if now.isEmpty { now = [mayMiss ? ShownProgram() : nil] }
            return now.contains(program) ? nil : otherProgram(port, of: "this Mac")
        case .server(let hostId, let port, let program):
            guard let host = state.host(hostId), case .done(_, let ports, _, _) = host.scan else {
                return nil
            }
            let same = ports.contains { $0.port == port && $0.program == program }
            return same ? nil : otherProgram(port, of: host.name.isolated)
        case .tunnel(let shown, let named):
            guard let now = state.tunnels.first(where: { $0.id == shown.id }) else {
                return "That tunnel is no longer in the list, so the question was closed."
            }
            let isSameProgram =
                now.program == shown.program && now.programBefore == shown.programBefore
            let isSame =
                now.status == shown.status && now.localPort == shown.localPort
                && now.serverPort == shown.serverPort
            if isSame, isSameProgram {
                guard shown.program == nil, let named,
                    case .done(_, let ports, _, _) = state.localScan,
                    !ports.contains(where: {
                        $0.port == shown.localPort && $0.notReached != true && $0.program == named
                    })
                else { return nil }
                return otherProgram(shown.localPort, of: "this Mac")
            }
            return isSame
                ? otherProgram(shown.localPort, of: "this Mac")
                : "That tunnel has changed, so the question was closed. Look at it again."
        }
    }

    /// The action for what the field holds, or `nil` when that is not a port number.
    public func action(typed: String = "") -> DaemonAction? {
        guard field != nil else { return action }
        guard let port = PortForm.port(typed) else { return nil }
        switch action {
        case .forward(let host, let serverPort, _):
            return .forward(host, serverPort: serverPort, localPort: port)
        case .expose(let host, let localPort, _, let openTo, let program):
            return .expose(
                host, localPort: localPort, serverPort: port, openTo: openTo, program: program)
        case .changePort(let tunnel, _):
            return .changePort(tunnel, port: port)
        default:
            return action
        }
    }

    static func port(_ typed: String) -> UInt16? {
        let typed = typed.trimmingCharacters(in: .whitespaces)
        // Swift also reads "+80" as a number.
        guard typed.allSatisfy(\.isASCII), typed.allSatisfy(\.isNumber),
            let port = UInt16(typed), port > 0
        else { return nil }
        return port
    }

    /// From the menu of a server port.
    static func chooseLocalPort(_ host: RemoteHost, _ port: ListeningPort) -> PortForm {
        PortForm(
            place: .serverPort(host.id, port.port),
            text: "Choose the port \(port.program?.isolated ?? "this program") gets on this Mac.",
            isWarning: false, field: Field(label: "Local port", value: "\(port.port)"),
            confirm: "Forward", confirmIsDefault: true,
            action: .forward(host.id, serverPort: port.port, localPort: port.port),
            about: .server(host.id, port.port, program: port.program))
    }

    /// From the menu of a port on this Mac.
    static func chooseServerPort(_ host: RemoteHost, _ port: ListeningPort) -> PortForm {
        PortForm(
            place: .localPort(host.id, port.port),
            text:
                "Choose the port \(port.program?.isolated ?? "this program") gets on \(host.name.isolated), for "
                + "the server only. If the server would open it to anyone, you are asked first.",
            isWarning: false, field: Field(label: "Server port", value: "\(port.port)"),
            confirm: "Expose", confirmIsDefault: true,
            action: .expose(
                host.id, localPort: port.port, serverPort: port.port, openTo: .serverOnly),
            about: .thisMac(port.port, ShownProgram(name: port.program)))
    }

    static func openToAnyone(_ host: RemoteHost, _ port: ListeningPort) -> PortForm {
        PortForm(
            place: .localPort(host.id, port.port),
            text: "Anyone who can reach \(host.name.isolated) will be able to connect to "
                + "\(port.program.map { "\($0.isolated) on " } ?? "")port \(port.port) on this Mac.",
            isWarning: true, field: nil, confirm: "Open to Anyone", confirmIsDefault: false,
            action: .expose(
                host.id, localPort: port.port, serverPort: port.port, openTo: .anyone,
                program: ShownProgram(name: port.program)),
            about: .thisMac(port.port, ShownProgram(name: port.program)))
    }

    /// Below a refused tunnel, when another port can help.
    init?(_ refusal: Refusal, of tunnel: Tunnel, in state: DaemonState) {
        guard let (label, free) = refusal.otherPort else { return nil }
        // A port on the wrong side cannot be changed with this action.
        guard (label == Self.local) == tunnel.isForward else { return nil }
        let host = state.host(tunnel.hostId)
        let name = host?.name ?? "the server"
        var toAnyone = false
        if case .expose(.anyone, _) = tunnel.direction { toAnyone = true }
        let program =
            toAnyone
            ? tunnel.program ?? state.shownProgram(on: tunnel.localPort)?.name : nil
        self.init(
            place: .tunnel(tunnel.id),
            text: refusal.sentence(tunnel, host: name, user: host?.target?.user, in: state)
                + (toAnyone
                    ? Self.newPortToAnyone(name) + Words.leadsTo(program, tunnel.localPort) : ""),
            isWarning: true,
            field: Field(
                label: label,
                value: "\(free ?? (tunnel.isForward ? tunnel.localPort : tunnel.serverPort))"),
            confirm: Self.confirm(isForward: tunnel.isForward, toAnyone: toAnyone),
            confirmIsDefault: !toAnyone,
            action: .changePort(tunnel.id, port: tunnel.serverPort),
            about: .tunnel(tunnel, named: program))
    }

    /// After a reply that says the user has to choose. `nil` when the list of tunnels shows it,
    /// or when no other port helps.
    init?(_ error: ActionError, to action: DaemonAction, in state: DaemonState) {
        let hostId: HostId
        let localPort: UInt16
        let serverPort: UInt16
        let place: Place
        switch action {
        case .forward(let host, let server, let local):
            (hostId, localPort, serverPort) = (host, local, server)
            place = .serverPort(host, server)
        case .expose(let host, let local, let server, _, _):
            (hostId, localPort, serverPort) = (host, local, server)
            place = .localPort(host, local)
        default: return nil
        }
        let host = state.host(hostId)
        let name = host?.name ?? "The server"
        switch error {
        case .refused(let refusal, nil):
            guard let (label, free) = refusal.otherPort else { return nil }
            var isForward = false
            if case .forward = action { isForward = true }
            guard (label == Self.local) == isForward else { return nil }
            var toAnyone = false
            var program = state.shownProgram(on: localPort)
            if case .expose(_, _, _, .anyone, let shown) = action {
                (toAnyone, program) = (true, shown)
            }
            self.init(
                place: place,
                text: refusal.sentence(
                    localPort: localPort, serverPort: serverPort, host: name,
                    user: host?.target?.user, in: state)
                    + (toAnyone
                        ? Self.newPortToAnyone(name) + Words.leadsTo(program?.name, localPort)
                        : ""),
                isWarning: true,
                field: Field(
                    label: label, value: "\(free ?? (isForward ? localPort : serverPort))"),
                confirm: Self.confirm(isForward: isForward, toAnyone: toAnyone),
                confirmIsDefault: !toAnyone, action: action,
                about: isForward
                    ? .server(
                        hostId, serverPort,
                        program: host?.scan.reached(serverPort)?.program)
                    : .thisMac(localPort, program))
        case .closed(let reason, nil):
            guard case .expose = action else { return nil }
            let nothing = "Nothing is open yet."
            let text: String
            let program = state.shownProgram(on: localPort)
            let leads = Words.leadsTo(program?.name, localPort)
            var confirm = "Open to Anyone"
            switch reason {
            case .wouldOpenToAnyone:
                text =
                    "\(name.isolated) would open port \(serverPort) to anyone.\(leads) \(nothing)"
            case .cannotTell(let cause):
                confirm = "Open Anyway"
                text =
                    cause == .noScan
                    ? "\(name.isolated) cannot be scanned, so the app cannot check who could connect to "
                        + "port \(serverPort) there. It may be open to anyone.\(leads) \(nothing)"
                    : "The scan cannot tell who could connect to port \(serverPort) on "
                        + "\(name.isolated). It may be open to anyone.\(leads) \(nothing)"
            // Nothing was opened, and only a new click may ask again.
            case .programChanged: return nil
            case .openedToAnyone:
                text =
                    "\(name.isolated) opened port \(serverPort) to anyone for a moment. Forward "
                    + "Port closed it at once.\(leads)"
            }
            self.init(
                place: place, text: text, isWarning: true, field: nil, confirm: confirm,
                confirmIsDefault: false,
                action: .expose(
                    hostId, localPort: localPort, serverPort: serverPort, openTo: .anyone,
                    program: program),
                about: .thisMac(localPort, program))
        default: return nil
        }
    }

    private init(
        place: Place, text: String, isWarning: Bool, field: Field?, confirm: String,
        confirmIsDefault: Bool, action: DaemonAction, about: About
    ) {
        self.place = place
        self.text = text
        self.isWarning = isWarning
        self.field = field
        self.confirm = confirm
        self.confirmIsDefault = confirmIsDefault && Command.send(action).mayBeDefault
        self.action = action
        self.about = about
    }

    private static func confirm(isForward: Bool, toAnyone: Bool) -> String {
        toAnyone ? "Open to Anyone" : isForward ? "Forward" : "Expose"
    }

    private static func newPortToAnyone(_ host: String) -> String {
        " Anyone who can reach \(host.isolated) will be able to connect to the new port."
    }

    fileprivate static let local = "Local port"
}

extension Scan {
    /// The row of the program that a tunnel to this port leads to.
    fileprivate func reached(_ port: UInt16) -> ListeningPort? {
        guard case .done(_, let ports, _, _) = self else { return nil }
        return ports.first { $0.port == port && $0.notReached != true }
    }
}

extension DaemonState {
    /// What listens on a port of this Mac, to send with a yes to "anyone".
    func shownProgram(on port: UInt16) -> ShownProgram? {
        if let row = localScan.reached(port) { return ShownProgram(name: row.program) }
        if case .done(_, _, _, let mayMiss) = localScan, !mayMiss { return nil }
        return ShownProgram()
    }
}

extension Refusal {
    /// The side on which another port can help, and a free one if the daemon found one.
    fileprivate var otherPort: (label: String, free: UInt16?)? {
        switch self {
        case .localPortTaken(_, let free), .localPortNeedsAdmin(let free):
            (PortForm.local, free)
        case .serverPortTaken, .serverPortNeedsRoot: ("Server port", nil)
        case .serverSaidNo, .other: nil
        }
    }
}
