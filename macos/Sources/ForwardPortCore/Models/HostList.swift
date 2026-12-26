/// The first screen: every host that is not hidden, and a line about all tunnels.
public struct HostList: Equatable, Sendable {
    public struct Row: Equatable, Sendable, Identifiable {
        public let id: HostId
        public let name: String
        public let detail: String
        /// A tunnel of this host that needs a look, such as "1 open to anyone".
        public let mark: String?
        public let status: StatusLine
    }

    public struct Section: Equatable, Sendable, Identifiable {
        public let title: String
        public let rows: [Row]

        public var id: String { title }
    }

    public static let filterHint = "Filter hosts"
    /// Below the list.
    public static let addHost = Choice("Add Host…", .addHost)
    static func addHost(_ problem: FileProblem?) -> Choice {
        Choice(addHost.title, addHost.command, why: problem?.hostsReason)
    }

    public let banners: [Banner]
    /// Opens the Tunnels screen. Missing only without any host.
    public let tunnels: StatusLine?
    public let sections: [Section]
    /// In place of the sections when there are none.
    public let message: Message?

    public init(_ state: DaemonState, clientId: ClientId?, filter: String = "") {
        banners = Self.banners(state)
        tunnels = state.hosts.isEmpty ? nil : state.tunnels.summary

        // A hidden host with a running tunnel shows: that tunnel must not be out of sight.
        let visible = state.hosts.filter { host in
            !host.hidden || state.tunnels(of: host.id).contains(where: \.isActive)
        }
        let shown = visible.filter {
            filter.matches(anyOf: [$0.name, $0.target?.user, $0.target?.address])
        }
        var groups: [Group: [(row: Row, first: Bool)]] = [:]
        for host in shown {
            let row = Row(host, state.tunnels(of: host.id), clientId: clientId)
            let first = row.mark != nil || host.connection.isBusy
            groups[Group(host.connection), default: []].append((row, first))
        }
        sections = Group.allCases.compactMap { group in
            guard let entries = groups[group] else { return nil }
            // Under "Other hosts", what goes on or went wrong is not left far down the list.
            let rows =
                group == .other
                ? entries.filter(\.first).map(\.row) + entries.filter { !$0.first }.map(\.row)
                : entries.map(\.row)
            return Section(title: group.title(rows.count), rows: rows)
        }

        if !shown.isEmpty {
            message = nil
        } else if state.hosts.isEmpty {
            message = Message(
                "No hosts yet",
                "Forward Port reads your hosts from ~/.ssh/config and found none there.",
                [Self.addHost(state.hostsFileProblem)])
        } else if visible.isEmpty {
            message = Message(
                "All hosts are hidden", "The settings list them, and can show each one again.",
                [Choice("Open Settings…", .openSettings)])
        } else {
            message = Message(
                "No host matches “\(filter)”",
                "The filter looks at host names, users and addresses.",
                [Choice("Clear Filter", .clearFilter)])
        }
    }

    private enum Group: CaseIterable {
        case needsLogin, disconnected, reconnecting, connected, other

        init(_ connection: Connection) {
            switch connection {
            case .needsLogin: self = .needsLogin
            case .dropped: self = .disconnected
            case .reconnecting: self = .reconnecting
            case .connected: self = .connected
            case .notConnected, .connecting, .loggingIn, .failed, .hostKeyChanged: self = .other
            }
        }

        func title(_ count: Int) -> String {
            switch self {
            case .needsLogin: "Needs login"
            case .disconnected: "Disconnected"
            case .reconnecting: "Reconnecting"
            case .connected: "Connected"
            case .other: "Other hosts (\(count))"
            }
        }
    }

    private static func banners(_ state: DaemonState) -> [Banner] {
        var banners = state.warnings.map { warning in
            switch warning {
            case .localNetwork(let hosts):
                Banner(
                    "macOS may be blocking the local network for Forward Port. "
                        + "\(count(hosts.count, "host")) could not be checked.",
                    Choice("Open System Settings", .openNetworkSettings))
            case .loginShell(let problem):
                Banner(
                    (problem == .timedOut
                        ? "Your login shell did not answer within 10 seconds. "
                        : "Your login shell could not be read. ")
                        + "Tools and keys that your shell profile sets up may be missing.")
            case .savedTunnelsNeedNewerBuild:
                Banner(FileProblem.savedTunnelsAreNewer)
            }
        }
        if let problem = state.hostsFileProblem { banners.append(Banner(problem.hostsSentence)) }
        if state.savedFileProblem != nil { banners.append(Banner(FileProblem.savedSentence)) }
        if let problem = state.settingsFileProblem {
            banners.append(Banner(problem.settingsSentence))
        }
        // One sentence for all hosts that dropped for the same reason.
        for (cause, what) in [
            (DropCause.networkChanged, "The network changed."), (.wokeUp, "This Mac woke up."),
        ] {
            let hosts = state.hosts.filter {
                if case .reconnecting(_, cause) = $0.connection { true } else { false }
            }
            guard !hosts.isEmpty else { continue }
            let tunnels = hosts.flatMap { state.tunnels(of: $0.id) }.filter(\.isActive).count
            let number =
                tunnels > 0 ? count(tunnels, "tunnel") : count(hosts.count, "host")
            banners.append(Banner("\(what) Reconnecting \(number)."))
        }
        return banners
    }
}

extension HostList.Row {
    fileprivate init(_ host: RemoteHost, _ tunnels: [Tunnel], clientId: ClientId?) {
        id = host.id
        name = host.name
        status = host.shortStatus(clientId: clientId)
        let active = tunnels.filter(\.isActive)
        switch host.connection {
        case .connected, .reconnecting, .needsLogin, .dropped:
            let number = active.isEmpty ? "No tunnels" : count(active.count, "tunnel")
            // More ports than these do not fit the line.
            let ports = active.map { "\($0.localPort)" }.joined(separator: ", ")
            detail = (1...3).contains(active.count) ? "\(number): \(ports)" : number
        default:
            detail = host.target?.jumpHost.map { "Through \($0.isolated)" } ?? host.login
        }

        var problems = active.filter(\.isProblem)
        switch host.connection {
        // The heading says it already.
        case .needsLogin, .dropped: problems.removeAll { $0.isOnlyStopped }
        default: break
        }
        mark = problems.isEmpty ? nil : problems.problemText
    }
}

extension Connection {
    fileprivate var isBusy: Bool {
        switch self {
        case .connecting, .loggingIn, .hostKeyChanged: true
        default: false
        }
    }
}

extension RemoteHost {
    fileprivate func shortStatus(clientId: ClientId?) -> StatusLine {
        switch connection {
        case .connected: return .good("Connected")
        case .reconnecting: return .waiting("Reconnecting")
        case .failed(let reason, _):
            return .bad(reason == .unreachable ? "Unreachable" : "Cannot connect")
        case .notConnected:
            switch reach {
            case .reachable: return .plain("Reachable")
            case .unreachable: return .bad("Unreachable")
            case .notChecked: return .plain("Not checked")
            }
        default: return status(clientId: clientId)
        }
    }

    /// For the top of the host's own page.
    func status(clientId: ClientId?) -> StatusLine {
        switch connection {
        case .notConnected: return .plain("Not connected")
        case .connecting: return .waiting("Connecting")
        case .loggingIn(let holder, _):
            return holder == clientId ? .login("Waiting for login") : .waiting("Logging in")
        case .connected(let ms): return .good("Connected, \(ms.grouped) ms")
        case .reconnecting(let attempt, _): return .waiting("Reconnecting, try \(attempt)")
        case .needsLogin: return .login("Needs login")
        case .dropped: return .bad("Disconnected")
        case .failed(let reason, _):
            return .bad(reason == .unreachable ? "Unreachable" : "Cannot connect")
        case .hostKeyChanged: return .bad("Blocked")
        }
    }
}

extension Int {
    /// "1,204", the same on every Mac: the app has English text only.
    var grouped: String {
        var digits = String(magnitude)
        var end = digits.count - 3
        while end > 0 {
            digits.insert(",", at: digits.index(digits.startIndex, offsetBy: end))
            end -= 3
        }
        return (self < 0 ? "-" : "") + digits
    }
}

extension Tunnel {
    fileprivate var isOnlyStopped: Bool { status == .stopped && !mayBeOpenToAnyone }
}

extension [Tunnel] {
    /// "1 open to anyone". One that no scan has confirmed counts as open.
    var openToAnyoneText: String? {
        let open = filter(\.mayBeOpenToAnyone)
        guard !open.isEmpty else { return nil }
        let sure = open.contains { $0.whoCanConnect == .anyone }
        return "\(open.count) \(sure ? "open to anyone" : "may be open to anyone")"
    }

    /// For tunnels that all need a look. A port open to anyone is always named.
    fileprivate var problemText: String {
        let rest = filter { !$0.mayBeOpenToAnyone }
        let look = rest.count == 1 ? "1 needs a look" : "\(rest.count) need a look"
        if let open = openToAnyoneText {
            return rest.isEmpty ? open : "\(open), \(look)"
        }
        let words = Set(rest.map(\.problemWord))
        return words.count == 1 ? "\(rest.count) \(words.first!)" : look
    }

    /// The line about all tunnels on the host list.
    var summary: StatusLine {
        let problems = filter(\.isProblem)
        let running = filter { $0.isActive && !$0.isProblem }
        if !problems.isEmpty {
            // When a host dropped, the rest that still works is worth knowing.
            guard problems.allSatisfy(\.isOnlyStopped), !running.isEmpty else {
                return .warning(problems.problemText)
            }
            return .warning("\(problems.count) stopped, \(running.count) active")
        }
        let reconnecting = running.filter { $0.status == .reconnecting }.count
        let active = running.count - reconnecting
        var parts: [String] = []
        if reconnecting > 0 { parts.append("\(reconnecting) reconnecting") }
        if active > 0 { parts.append("\(active) active") }
        if parts.isEmpty { parts.append("None active") }
        let saved = count - running.count
        if reconnecting == 0, active > 0, saved > 0 { parts.append("\(saved) not running") }
        return .plain(parts.joined(separator: ", "))
    }
}

extension Tunnel {
    fileprivate var problemWord: String {
        switch status {
        case .closed: "closed"
        case .refused: "refused"
        case .stopped: "stopped"
        default: answering == .no ? "not answering" : "to look at"
        }
    }
}
