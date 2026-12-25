/// What the menu bar icon says. `problem` covers a broken tunnel, a port open to anyone
/// and a login that is waiting.
public enum MenuBarStatus: String, CaseIterable, Sendable {
    case idle, active, problem

    /// Only for the Mac check, where the user picks a state to see its icon.
    public var name: String {
        switch self {
        case .idle: "Idle"
        case .active: "Active"
        case .problem: "Problem"
        }
    }

    /// Tooltip, and what VoiceOver reads.
    public var label: String {
        switch self {
        case .idle: "Forward Port, no tunnels"
        case .active: "Forward Port, tunnels running"
        case .problem: "Forward Port, needs attention"
        }
    }

    /// The drawing from `docs/design-src/popover.mjs`. The states differ in shape, not
    /// colour, because the menu bar picks the colour.
    public var icon: [IconLine] {
        switch self {
        case .idle:
            [
                IconLine((9.5, 1.5), (9.5, 14.5)),
                IconLine((1.5, 8), (6, 8)),
                IconLine((3.8, 5.8), (6, 8), (3.8, 10.2)),
            ]
        case .active:
            [
                IconLine((8, 1.5), (8, 4.5)),
                IconLine((8, 11.5), (8, 14.5)),
                IconLine((1.5, 8), (13.5, 8)),
                IconLine((10, 4.5), (13.5, 8), (10, 11.5)),
            ]
        case .problem:
            [
                IconLine((7, 1.5), (7, 4.5)),
                IconLine((7, 11.5), (7, 14.5)),
                IconLine((1.5, 8), (8.5, 8)),
                IconLine((12.5, 4.2), (12.5, 9.2), width: 2.3),
                IconLine((12.5, 12), (12.5, 12.1), width: 2.3),
            ]
        }
    }
}

/// The icon together with its tooltip, which VoiceOver reads too.
public struct MenuBarItem: Equatable, Sendable {
    public let status: MenuBarStatus
    public let label: String

    init(_ status: MenuBarStatus, _ label: String? = nil) {
        self.status = status
        self.label = label.map { "Forward Port, \($0)" } ?? status.label
    }

    init(_ state: DaemonState, clientId: ClientId?) {
        if let open = state.tunnels.openToAnyoneText {
            self.init(.problem, open)
        } else if state.tunnels.contains(where: \.isProblem)
            || state.hosts.contains(where: { $0.connection.waitsForUser(clientId) })
        {
            self.init(.problem)
        } else {
            self.init(state.tunnels.contains(where: \.isActive) ? .active : .idle)
        }
    }

    /// While there is no state: the icon must not look as if no port was open.
    init(_ link: Link) {
        switch link {
        case .starting, .connected: self.init(.idle, "starting")
        case .waitingToTakeOver, .reconnecting(.handover):
            self.init(.problem, "changing to a newer version")
        case .reconnecting(.lost): self.init(.problem, "connection lost")
        case .updateNeeded: self.init(.problem, "update needed")
        case .failed: self.init(.problem, "not running")
        }
    }
}

extension Connection {
    fileprivate func waitsForUser(_ clientId: ClientId?) -> Bool {
        switch self {
        case .needsLogin, .hostKeyChanged: true
        case .loggingIn(let holder, _): holder == clientId
        default: false
        }
    }
}

/// Connected points in a square of 16 by 16, with y going down, drawn with round ends.
public struct IconLine: Sendable {
    public static let square = 16.0

    public let points: [(x: Double, y: Double)]
    public let width: Double

    init(_ points: (x: Double, y: Double)..., width: Double = 1.7) {
        self.points = points
        self.width = width
    }
}
