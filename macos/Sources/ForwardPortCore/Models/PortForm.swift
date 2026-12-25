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

    /// The action for what the field holds, or `nil` when that is not a port number.
    public func action(typed: String = "") -> DaemonAction? {
        guard field != nil else { return action }
        guard let port = PortForm.port(typed) else { return nil }
        switch action {
        case .forward(let host, let serverPort, _):
            return .forward(host, serverPort: serverPort, localPort: port)
        case .expose(let host, let localPort, _, let openTo):
            return .expose(host, localPort: localPort, serverPort: port, openTo: openTo)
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
            text: "Choose the port \(port.program ?? "this program") gets on this Mac.",
            isWarning: false, field: Field(label: "Local port", value: "\(port.port)"),
            confirm: "Forward", confirmIsDefault: true,
            action: .forward(host.id, serverPort: port.port, localPort: port.port))
    }

    /// From the menu of a port on this Mac.
    static func chooseServerPort(_ host: RemoteHost, _ port: ListeningPort) -> PortForm {
        PortForm(
            place: .localPort(host.id, port.port),
            text: "Choose the port \(port.program ?? "this program") gets on \(host.name), for "
                + "the server only. If the server would open it to anyone, you are asked first.",
            isWarning: false, field: Field(label: "Server port", value: "\(port.port)"),
            confirm: "Expose", confirmIsDefault: true,
            action: .expose(
                host.id, localPort: port.port, serverPort: port.port, openTo: .serverOnly))
    }

    static func openToAnyone(_ host: RemoteHost, _ port: ListeningPort) -> PortForm {
        PortForm(
            place: .localPort(host.id, port.port),
            text: "Anyone who can reach \(host.name) will be able to connect to port "
                + "\(port.port) on this Mac.",
            isWarning: true, field: nil, confirm: "Open to Anyone", confirmIsDefault: false,
            action: .expose(host.id, localPort: port.port, serverPort: port.port, openTo: .anyone))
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
        self.init(
            place: .tunnel(tunnel.id),
            text: refusal.sentence(tunnel, host: name, user: host?.target?.user, in: state)
                + (toAnyone ? Self.newPortToAnyone(name) : ""),
            isWarning: true,
            field: Field(
                label: label,
                value: "\(free ?? (tunnel.isForward ? tunnel.localPort : tunnel.serverPort))"),
            confirm: Self.confirm(isForward: tunnel.isForward, toAnyone: toAnyone),
            confirmIsDefault: !toAnyone,
            action: .changePort(tunnel.id, port: tunnel.serverPort))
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
        case .expose(let host, let local, let server, _):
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
            if case .expose(_, _, _, .anyone) = action { toAnyone = true }
            self.init(
                place: place,
                text: refusal.sentence(
                    localPort: localPort, serverPort: serverPort, host: name,
                    user: host?.target?.user, in: state)
                    + (toAnyone ? Self.newPortToAnyone(name) : ""),
                isWarning: true,
                field: Field(
                    label: label, value: "\(free ?? (isForward ? localPort : serverPort))"),
                confirm: Self.confirm(isForward: isForward, toAnyone: toAnyone),
                confirmIsDefault: !toAnyone, action: action)
        case .closed(let reason, nil):
            guard case .expose = action else { return nil }
            let nothing = "Nothing is open yet."
            let text: String
            var confirm = "Open to Anyone"
            switch reason {
            case .wouldOpenToAnyone:
                text = "\(name) would open port \(serverPort) to anyone. \(nothing)"
            case .cannotTell(let cause):
                confirm = "Open Anyway"
                text =
                    cause == .noScan
                    ? "\(name) cannot be scanned, so the app cannot check who could connect to "
                        + "port \(serverPort) there. It may be open to anyone. \(nothing)"
                    : "The scan cannot tell who could connect to port \(serverPort) on \(name). "
                        + "It may be open to anyone. \(nothing)"
            case .openedToAnyone, .programChanged:
                text =
                    "\(name) opened port \(serverPort) to anyone for a moment. Forward Port "
                    + "closed it at once."
            }
            self.init(
                place: place, text: text, isWarning: true, field: nil, confirm: confirm,
                confirmIsDefault: false,
                action: .expose(
                    hostId, localPort: localPort, serverPort: serverPort, openTo: .anyone))
        default: return nil
        }
    }

    private init(
        place: Place, text: String, isWarning: Bool, field: Field?, confirm: String,
        confirmIsDefault: Bool, action: DaemonAction
    ) {
        self.place = place
        self.text = text
        self.isWarning = isWarning
        self.field = field
        self.confirm = confirm
        self.confirmIsDefault = confirmIsDefault
        self.action = action
    }

    private static func confirm(isForward: Bool, toAnyone: Bool) -> String {
        toAnyone ? "Open to Anyone" : isForward ? "Forward" : "Expose"
    }

    private static func newPortToAnyone(_ host: String) -> String {
        " Anyone who can reach \(host) will be able to connect to the new port."
    }

    fileprivate static let local = "Local port"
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
