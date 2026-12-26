/// The page of one host: its tunnels, and the ports of both sides.
public struct HostDetail: Equatable, Sendable {
    public enum Side: Sendable, CaseIterable {
        case server, thisMac
    }

    public struct Tab: Equatable, Sendable {
        public let side: Side
        public let title: String
    }

    public struct Tunnels: Equatable, Sendable {
        /// Above the two sides of the rows.
        public static let titles = ["This Mac", "Server"]

        public let rows: [TunnelRow]
        /// In place of rows.
        public let empty: String?
        public let showAll: Choice?
        /// Below the rows: these tunnels are set to start at login and will not.
        public let loginHint: Banner?
    }

    public struct PortRow: Equatable, Sendable, Identifiable {
        /// A port can be there twice, for two programs on different addresses.
        public struct ID: Hashable, Sendable {
            let port: UInt16
            let addresses: [String]
            let program: String?
            /// Tells rows apart that are the same in all of these.
            let copy: Int
        }

        public let id: ID
        public let port: String
        public let program: String
        public let programIsKnown: Bool
        public let detail: String
        /// The tooltip of `detail`: the addresses, after the note when there is one, because a long
        /// program name can push the end of the note out of the row.
        public let detailHelp: String
        /// `detail` says why the port cannot be had: no button and no menu.
        public let isNotReached: Bool
        /// The tunnel this port already has, in place of the button.
        public let tunnel: StatusLine?
        public let main: Choice?
        public let menuLabel: String
        public let menu: [MenuEntry]
        public let form: PortForm?
    }

    public struct Ports: Equatable, Sendable {
        public let rows: [PortRow]
        /// "Show 2 System Ports".
        public let system: Choice?
    }

    public enum Body: Equatable, Sendable {
        case ports(Ports)
        case message(Message)
        /// The user types the port, because the server cannot be scanned.
        case byNumber(ByNumber)
    }

    public static let filterHint = "Filter by port or program"
    public static let backLabel = "Back to hosts"
    public static let menuLabel = "Host actions"
    public static let tabsLabel = "Ports to show"
    public static let scanLabel = "Scan again"

    public let id: HostId
    public let name: String
    public let login: String
    public let status: StatusLine
    public let menu: [MenuEntry]
    /// About the host itself, whatever it does.
    public let sameName: String?
    /// Above everything else: ssh waits for a security key.
    public let touch: Banner?
    /// Below the notes of a list that may miss ports.
    public let typePort: Choice?
    /// Always there when the host has running tunnels, whatever the rest of the page says.
    public let tunnels: Tunnels?
    /// Empty when the message is about the whole host.
    public let tabs: [Tab]
    public let side: Side
    public let showsFilter: Bool
    /// Small text above the list.
    public let notes: [String]
    public let body: Body
    /// About a port that is not in the list, so no row has it. Goes above the list.
    public let form: PortForm?
    /// Missing when there is nothing to scan.
    public let scanned: ScanAge?
    public let scanAgain: Command

    /// "Scanned 8 s ago". Apart from the rest of the page, because it changes every second.
    public struct ScanAge: Equatable, Sendable {
        fileprivate let scan: Scan

        /// `now` is in Unix seconds.
        public func text(now: Int) -> String { HostDetail.scanned(scan, now: now) }
    }

    /// What the user has set on this page.
    public struct Input: Equatable, Sendable {
        public var side = Side.server {
            didSet {
                guard side != oldValue else { return }
                numberProblem = nil
                typesPort = false
            }
        }
        /// The fields for a port number are open in place of a list that may miss ports.
        public internal(set) var typesPort = false
        public var filter = ""
        public var showsSystemPorts = false
        public var form: PortForm? {
            didSet {
                typed = form?.field?.value ?? ""
                formProblem = nil
            }
        }
        // A text field may write the same text again when Return ends the editing. That must not
        // take away the message that Return has just brought.
        /// In the field of `form`.
        public var typed = "" {
            didSet { if typed != oldValue { formProblem = nil } }
        }
        /// Below that field, after a try with something that is no port number.
        public internal(set) var formProblem: String?
        /// In the two fields of `ByNumber`.
        public var serverPort = "" {
            didSet { if serverPort != oldValue { numberProblem = nil } }
        }
        public var localPort = "" {
            didSet { if localPort != oldValue { numberProblem = nil } }
        }
        /// The same two on the side of this Mac. Apart, so that a number typed for a forward
        /// never turns up where it would expose a port.
        public var exposeLocalPort = "" {
            didSet { if exposeLocalPort != oldValue { numberProblem = nil } }
        }
        public var exposeServerPort = "" {
            didSet { if exposeServerPort != oldValue { numberProblem = nil } }
        }
        public internal(set) var numberProblem: String?
        public var accepted: Set<ProgramChange> = []

        public init() {}

        fileprivate var typesNumbers: Bool {
            let typed =
                side == .server ? [serverPort, localPort] : [exposeLocalPort, exposeServerPort]
            return typed.contains { !$0.isBlank }
        }
    }

    /// `nil` when the host has left the list. `hasLoginWindow` counts only while the host waits
    /// for a login here.
    public init?(
        _ hostId: HostId, in state: DaemonState, clientId: ClientId?, input: Input = Input(),
        hasLoginWindow: Bool = true, loginItem: LoginItem? = nil
    ) {
        guard let host = state.host(hostId) else { return nil }
        let all = state.tunnels(of: hostId)
        id = hostId
        name = host.name
        login = host.login
        status = host.status(clientId: clientId)
        menu = Self.menu(host, all, in: state)
        sameName =
            host.alsoInSshConfig == true
            ? "Your SSH config also has a host \(host.name.isolated). This one is used here." : nil
        touch = host.touchKey.map { Banner(Words.touch($0)) }
        side = input.side
        scanAgain = .send(.scan(hostId))

        var whole = Self.wholeMessage(
            host, all, clientId: clientId, hasLoginWindow: hasLoginWindow,
            hostsProblem: state.hostsFileProblem)
        var connection = whole == nil ? Self.connectionMessage(host, all) : nil
        let connecting: String? =
            switch host.connection {
            case .notConnected: "Connecting"
            case .needsLogin: "Logging in"
            case .dropped: "Reconnecting"
            case .failed, .hostKeyChanged: "Trying again"
            case .connecting, .loggingIn, .connected, .reconnecting: nil
            }
        if let connecting, let opens = state.connectingOpensToAnyone(hostId, connecting) {
            whole?.warnOfConnecting(opens)
            connection?.warnOfConnecting(opens)
        }
        let isServer = input.side == .server
        let scan = isServer ? host.scan : state.localScan

        var list = Self.Listing(
            host, all, scan: scan, input: input, every: state.settings.scanEverySeconds,
            hostsProblem: state.hostsFileProblem)
        if let message = whole ?? connection { list.body = .message(message) }
        let hasList = whole == nil && connection == nil
        notes = hasList ? list.notes : []
        showsFilter = hasList && list.showsFilter
        scanned = hasList ? ScanAge(scan: scan) : nil
        typePort = hasList ? list.typePort : nil

        tabs =
            whole != nil
            ? []
            : [
                Tab(
                    side: .server,
                    title: "Server Ports"
                        + (connection == nil ? Self.number(host.scan, all, .server) : "")),
                Tab(
                    side: .thisMac,
                    title: "This Mac’s Ports" + Self.number(state.localScan, all, .thisMac)),
            ]
        var hint: String?
        if case .ports = list.body { hint = isServer ? "Forward" : "Expose" }
        // The field in use comes first, then what is highest on the page.
        var numbersHaveKey = false
        if hasList, case .byNumber = list.body {
            numbersHaveKey = input.form == nil && input.typesNumbers
        }
        var returnKey = ReturnKey(
            isTaken: input.form != nil || numbersHaveKey
                || (showsFilter && !input.filter.isBlank))
        tunnels = Self.tunnels(
            all, in: state, input: input, hint: hint, showsEmpty: whole == nil,
            loginItem: loginItem, returnKey: &returnKey)
        switch list.body {
        case .message(var message):
            message.choices = returnKey.give(to: message.choices)
            list.body = .message(message)
        case .byNumber(var numbers):
            numbers.forwardIsDefault = numbersHaveKey || returnKey.take()
            list.body = .byNumber(numbers)
        case .ports: break
        }
        body = list.body

        // A form that no row on this page has. The one for another side waits there.
        var loose: PortForm?
        if hasList, let form = input.form {
            var rowHasIt = false
            if case .ports(let ports) = list.body {
                rowHasIt = ports.rows.contains { $0.form != nil }
            }
            switch form.place {
            case .serverPort(hostId, _) where isServer && !rowHasIt: loose = form
            case .localPort(hostId, _) where !isServer && !rowHasIt: loose = form
            default: break
            }
        }
        form = loose
    }

    private static func menu(
        _ host: RemoteHost, _ tunnels: [Tunnel], in state: DaemonState
    ) -> [MenuEntry] {
        var menu: [MenuEntry] = []
        switch host.connection {
        case .connected, .connecting, .reconnecting:
            let active = tunnels.filter(\.isActive).count
            let title =
                active == 0
                ? "Disconnect"
                : "Disconnect and Stop \(count(active, "Tunnel"))"
            menu.append(.item(title, .send(.disconnect(host.id))))
        default: break
        }
        let hide = host.hidden ? "Show in the List" : "Hide Host"
        if let problem = state.hostsFileProblem {
            menu.append(.unavailable(title: hide, why: problem.hostsReason))
        } else {
            menu.append(.item(hide, .send(.hideHost(host.id, hidden: !host.hidden))))
        }
        if host.source == .added {
            menu.append(.divider)
            if let why = keeps(host, tunnels, in: state) {
                menu.append(.unavailable(title: "Remove Host", why: why))
            } else {
                menu.append(.item("Remove Host", .send(.removeHost(host.id))))
            }
        }
        return menu
    }

    /// Why the daemon would not remove this host now.
    private static func keeps(
        _ host: RemoteHost, _ tunnels: [Tunnel], in state: DaemonState
    ) -> String? {
        if let problem = state.hostsFileProblem { return problem.hostsReason }
        switch host.connection {
        case .connected, .reconnecting: return "Disconnect it before you remove it."
        case .connecting, .loggingIn: return "It is connecting. Cancel that first."
        case .notConnected, .needsLogin, .dropped, .failed, .hostKeyChanged: break
        }
        // The ones that have ended go away with the host.
        let runs = tunnels.contains {
            switch $0.status {
            case .opening, .checking, .open, .reconnecting: true
            case .closed, .refused, .stopped, .notRunning: false
            }
        }
        if runs { return "Stop its tunnels before you remove it." }
        let through = state.hosts.first { $0.target?.jumpNames.contains(host.id.rawValue) == true }
        return through.map { "\($0.name.isolated) connects through it." }
    }

    // MARK: tunnels

    private static func tunnels(
        _ all: [Tunnel], in state: DaemonState, input: Input, hint: String?, showsEmpty: Bool,
        loginItem: LoginItem?, returnKey: inout ReturnKey
    ) -> Tunnels? {
        let active = all.filter(\.isActive)
        guard !active.isEmpty else {
            guard showsEmpty else { return nil }
            let more = hint.map { " \($0) a port below to start one." } ?? ""
            return Tunnels(
                rows: [], empty: "No active tunnels.\(more)", showAll: nil, loginHint: nil)
        }
        let limit = 3
        // When some do not fit, the ones that need a look are never among those.
        let shown = active.count > limit ? active.problemsFirst : active
        let left = Array(shown.dropFirst(limit)).openToAnyoneText.map { ", \($0)" } ?? ""
        return Tunnels(
            rows: shown.prefix(limit).map {
                TunnelRow(
                    $0, in: state, accepted: input.accepted, form: input.form,
                    loginItem: loginItem, returnKey: &returnKey)
            },
            empty: nil,
            showAll: active.count > limit
                ? Choice(
                    "Show All \(all.count) Tunnels\(left)", .showTunnels(active[0].hostId))
                : nil,
            loginHint: loginItem?.hint(active))
    }

    // MARK: messages in place of the ports

    /// About the host as a whole.
    private static func wholeMessage(
        _ host: RemoteHost, _ tunnels: [Tunnel], clientId: ClientId?, hasLoginWindow: Bool,
        hostsProblem: FileProblem?
    ) -> Message? {
        let name = host.name
        let connecting = Message(
            "Connecting to \(name.isolated)", "The ports show when the connection is ready.",
            [Choice("Cancel", .send(.disconnect(host.id)))])
        func tryAgain(isDefault: Bool) -> Choice {
            Choice("Try Again", .send(.connect(host.id)), isDefault: isDefault)
        }
        let hide = Choice.hide(host.id, hostsProblem)
        switch host.connection {
        case .notConnected:
            return Message(
                "Not connected", "Connect to see which ports are listening on \(name.isolated).",
                [Choice("Connect", .send(.connect(host.id)), isDefault: true)])
        case .connecting: return connecting
        case .loggingIn(let holder, let client):
            if holder == clientId {
                // The question comes right after the state, and its window can be closed.
                guard hasLoginWindow else { return connecting }
                return Message(
                    "\(name.isolated) is waiting for you",
                    "It asks a question in a separate window.",
                    [Choice("Show Window", .showLogin(host.id), isDefault: true)])
            }
            let closing = client == .tui ? "the terminal version" : "the other window"
            return Message(
                "Logging in from \(client.place)",
                "Finish the login there. If \(closing) closes, the login is cancelled.")
        case .failed(let reason, let text):
            return failed(
                reason, host, sshText: text,
                [hide, tryAgain(isDefault: reason != .hostKeyChanged)])
        case .hostKeyChanged:
            return keyChanged(
                host, [Choice("Show Details…", .showKeyChange(host.id), isDefault: true)])
        case .connected where host.scan == .noShell:
            return Message(
                "\(name.isolated) has no shell",
                "The login works, but the server runs no commands, so its ports cannot be "
                    + "scanned. Git hosts usually work this way.", [hide])
        case .connected, .reconnecting, .needsLogin, .dropped:
            return nil
        }
    }

    /// Also in the window of a login that ends this way.
    static func keyChanged(_ host: RemoteHost, _ choices: [Choice] = []) -> Message {
        var name = host.name
        if case .hostKeyChanged(let change) = host.connection, let jump = change.jumpHost {
            name = jump
        }
        return Message(
            "The host key of \(name.isolated) changed",
            "Forward Port did not connect. See what changed before you go on.", choices)
    }

    /// Also in the window of a login that ends this way.
    static func failed(
        _ reason: ConnectFailure, _ host: RemoteHost, sshText: [String], _ choices: [Choice] = []
    ) -> Message {
        let name = host.name
        let address = host.target?.address ?? name
        let port = host.target?.port ?? 22
        let (title, text) =
            switch reason {
            case .unreachable:
                (
                    "Cannot reach \(name.isolated)",
                    "\(address.isolated) did not answer on port \(port). Check that the server is on, and "
                        + "that you are on the right network or VPN."
                )
            case .portClosed:
                (
                    "Cannot connect to \(name.isolated)",
                    "\(address.isolated) answers, but not on port \(port). Check the port, and that the "
                        + "server accepts SSH."
                )
            case .nameNotFound:
                (
                    "Cannot find \(name.isolated)",
                    "There is no address for \(address.isolated). Check the name, and that you are on the "
                        + "right network or VPN."
                )
            case .loginRefused:
                (
                    "\(name.isolated) refused the login",
                    "It accepted none of the keys or answers for "
                        + "\(host.target?.user.isolated ?? "this user")."
                )
            case .hostKeyChanged:
                (
                    "The host key of \(name.isolated) changed",
                    "Forward Port did not connect. The server is not the one your Mac knows."
                )
            case .other:
                ("Cannot connect to \(name.isolated)", "ssh ended before the login was done.")
            }
        return Message(title, text, sshText: sshText, choices)
    }

    /// In place of the ports, while the host is not connected.
    private static func connectionMessage(_ host: RemoteHost, _ tunnels: [Tunnel]) -> Message? {
        // They open again with the next connection.
        let stopped = tunnels.filter { $0.status == .stopped }.count
        let restart =
            switch stopped {
            case 0: ""
            case 1: " The tunnel is stopped until then."
            default: " The tunnels are stopped until then."
            }
        switch host.connection {
        case .needsLogin:
            // The daemon says the same after a first try and after a drop. Only a stopped tunnel
            // proves that there was a connection, so without one nothing is said about a drop.
            let text =
                stopped == 0
                ? "Connecting needs your passphrase, a password, a code, or your OK for a new host "
                    + "key. Log In… asks for it."
                : "The connection dropped, and reconnecting needs your passphrase, password or a "
                    + "code." + restart
            return Message(
                "\(host.name.isolated) needs you to log in", text,
                [Choice("Log In…", .send(.connect(host.id)), isDefault: true)])
        case .dropped:
            // The daemon says "dropped" only when automatic reconnect is off.
            let whose =
                switch stopped {
                case 0: ""
                case 1: " for this tunnel"
                default: " for these tunnels"
                }
            return Message(
                "The connection dropped", "Automatic reconnect is off\(whose).",
                [Choice("Reconnect", .send(.connect(host.id)), isDefault: true)])
        case .reconnecting:
            return Message(
                "Waiting for the connection",
                "The ports show again when \(host.name.isolated) is back.")
        default: return nil
        }
    }

    // MARK: ports

    /// "Scanned 8 s ago".
    static func scanned(_ scan: Scan, now: Int) -> String {
        guard case .done(let at, _, _, _) = scan else {
            switch scan {
            case .scanning: return "Scanning…"
            case .failed: return "Scan failed"
            default: return "Not scanned"
            }
        }
        let seconds = max(0, now - at)
        switch seconds {
        case ..<2: return "Scanned just now"
        case ..<60: return "Scanned \(seconds) s ago"
        case ..<3600: return "Scanned \(seconds / 60) min ago"
        default: return "Scanned \(seconds / 3600) h ago"
        }
    }

    /// " (14)", or nothing when no scan has told.
    private static func number(_ scan: Scan, _ tunnels: [Tunnel], _ side: Side) -> String {
        guard case .done(_, let ports, let leftOut, let mayMiss) = scan else { return "" }
        // "(0)" would say that nothing listens.
        guard !mayMiss || !ports.isEmpty else { return "" }
        let hidden =
            side == .server ? 0 : ports.filter { $0.isHidden(tunnels) }.count
        return " (\(ports.count + leftOut - hidden))"
    }

    /// The ports of one side, or why there are none.
    private struct Listing {
        var body: Body
        var notes: [String] = []
        var showsFilter = false
        var typePort: Choice?

        init(
            _ host: RemoteHost, _ tunnels: [Tunnel], scan: Scan, input: Input, every: Int,
            hostsProblem: FileProblem?
        ) {
            let isServer = input.side == .server
            switch scan {
            case .done(_, let ports, let leftOut, let mayMiss):
                if mayMiss, ports.isEmpty || input.typesPort {
                    var numbers =
                        isServer
                        ? ByNumber(host, problem: .mayMiss, sshText: [], hostsProblem: hostsProblem)
                        : ByNumber(exposingTo: host, problem: .mayMiss, sshText: [])
                    if !ports.isEmpty {
                        numbers.others = [Choice("Show the List", .showPortFields(false))]
                    }
                    body = .byNumber(numbers)
                    return
                }
                guard !ports.isEmpty else {
                    body = .message(
                        isServer
                            ? Message(
                                "No ports found",
                                "The scan found nothing listening on \(host.name.isolated). It looks "
                                    + "again every \(count(every, "second")).")
                            : Message(
                                "Nothing to expose",
                                "No program on this Mac is listening on a port."))
                    return
                }
                showsFilter = true
                if mayMiss {
                    let what = isServer ? host.name.isolated : "this Mac"
                    notes.append(ByNumber.mayMiss(what))
                    typePort = Choice("Type a Port Number…", .showPortFields(true))
                }
                if isServer, ports.contains(where: { $0.program == nil }) {
                    let who = host.target?.user.isolated ?? "your login"
                    notes.append(
                        "Some names are missing because \(who) can only see its own programs on "
                            + "this server.")
                }
                if leftOut > 0 {
                    notes.append(
                        "\(leftOut.grouped) more \(leftOut == 1 ? "port is" : "ports are") not "
                            + "listed.")
                }
                body = Self.list(ports, host, tunnels, input)
            case .notScanned, .scanning:
                body = .message(
                    isServer
                        ? Message(
                            "Scanning ports", "Reading what is listening on \(host.name.isolated).")
                        : Message("Scanning ports", "Reading what is listening on this Mac."))
            case .noTool, .noShell:
                body =
                    isServer
                    ? .byNumber(
                        ByNumber(
                            host, problem: .noTool, sshText: [], hostsProblem: hostsProblem))
                    : .byNumber(ByNumber(exposingTo: host, problem: .noTool, sshText: []))
            case .failed(let text):
                body =
                    isServer
                    ? .byNumber(
                        ByNumber(
                            host, problem: .failed, sshText: text, hostsProblem: hostsProblem))
                    : .byNumber(ByNumber(exposingTo: host, problem: .failed, sshText: text))
            }
        }

        private static func list(
            _ ports: [ListeningPort], _ host: RemoteHost, _ tunnels: [Tunnel], _ input: Input
        ) -> Body {
            let filtered = !input.filter.isBlank
            // The filter also looks at the hidden ones.
            let hidden =
                input.side == .server || filtered ? 0 : ports.filter { $0.isHidden(tunnels) }.count
            let samePort = Dictionary(grouping: ports, by: \.port)
            var copies: [PortRow.ID: Int] = [:]
            let rows = ports.compactMap { port -> PortRow? in
                guard
                    input.filter.matches(
                        anyOf: ["\(port.port)", port.program, port.usually] + port.addresses)
                else { return nil }
                if hidden > 0, !input.showsSystemPorts, port.isHidden(tunnels) { return nil }
                let plain = PortRow.ID(
                    port: port.port, addresses: port.addresses, program: port.program, copy: 0)
                let copy = copies[plain, default: 0]
                copies[plain] = copy + 1
                let twins = samePort[port.port] ?? []
                return PortRow(port, copy: copy, twins: twins, host, tunnels, input)
            }
            guard !rows.isEmpty || hidden > 0 else {
                return .message(
                    Message(
                        "No match for “\(input.filter)”",
                        "The filter looks at port numbers and program names.",
                        [Choice("Clear Filter", .clearFilter)]))
            }
            let system =
                hidden == 0
                ? nil
                : input.showsSystemPorts
                    ? Choice("Hide System Ports", .showSystemPorts(false))
                    : Choice(
                        "Show \(count(hidden, "System Port"))", .showSystemPorts(true))
            return .ports(Ports(rows: rows, system: system))
        }
    }
}

extension ListeningPort {
    /// A system port that has no tunnel on this host.
    fileprivate func isHidden(_ tunnels: [Tunnel]) -> Bool {
        system && !tunnels.contains { !$0.isForward && $0.localPort == port && $0.isActive }
    }
}

extension HostDetail.PortRow {
    fileprivate init(
        _ port: ListeningPort, copy: Int, twins: [ListeningPort], _ host: RemoteHost,
        _ tunnels: [Tunnel], _ input: HostDetail.Input
    ) {
        let isServer = input.side == .server
        id = ID(port: port.port, addresses: port.addresses, program: port.program, copy: copy)
        self.port = "\(port.port)"
        program = port.program ?? "Unknown"
        programIsKnown = port.program != nil
        let usually = port.usually.map { ", \(port.port) is usually \($0)" } ?? ""
        let addresses = port.addresses.joined(separator: ", ") + usually
        // Found in all twins: the reached one can be a hidden system port.
        let reached = twins.first { $0.notReached != true }

        // With two programs on one port, the tunnel's own program tells which row it is. When
        // it does not, every one of them shows it.
        let candidates = tunnels.filter {
            $0.isForward == isServer && $0.isActive
                && (isServer ? $0.serverPort : $0.localPort) == port.port
        }
        let named = twins.count > 1 && twins.contains { $0.program != nil }
        let own = candidates.filter { tunnel in
            guard named, twins.contains(where: { $0.program == tunnel.program }) else {
                return true
            }
            return tunnel.program == port.program
        }
        let line = own.lazy.compactMap(\.portLine).first
        let worst = own.first(where: \.mayBeOpenToAnyone)?.portLine
        tunnel = worst ?? line

        isNotReached = tunnel == nil && port.notReached == true
        if !isNotReached {
            detail = addresses
        } else if let reached {
            let other = reached.program?.isolated ?? "an unknown program"
            detail = "ssh reaches \(other) on port \(port.port), not this one"
        } else {
            // Our own tunnel is what is left out of the list.
            detail = "Port \(port.port) leads to one of your tunnels, not to this program"
        }
        detailHelp = isNotReached ? "\(detail)\n\(addresses)" : addresses

        let place: PortForm.Place =
            isServer ? .serverPort(host.id, port.port) : .localPort(host.id, port.port)
        form = input.form?.place == place && copy == 0 && reached == port ? input.form : nil

        guard tunnel == nil, !isNotReached else {
            (main, menuLabel, menu) = (nil, "", [])
            return
        }
        let number = port.port
        if isServer {
            let forward = Command.send(.forward(host.id, serverPort: number, localPort: number))
            main = Choice("Forward", label: "Forward port \(number) to this Mac", forward)
            menuLabel = "Choose local port for \(number)"
            menu = [
                .item("Forward to localhost:\(number)", forward),
                .item("Choose Local Port…", .ask(.chooseLocalPort(host, port))),
            ]
        } else {
            let expose = Command.send(
                .expose(host.id, localPort: number, serverPort: number, openTo: .serverOnly))
            main = Choice("Expose", label: "Expose port \(number) on the server only", expose)
            menuLabel = "Choose who can connect to port \(number)"
            menu = [
                .item("Expose on the Server Only", expose),
                .item("Open to Anyone…", .ask(.openToAnyone(host, port))),
                .divider,
                .item("Choose Server Port…", .ask(.chooseServerPort(host, port))),
            ]
        }
    }
}

extension Tunnel {
    /// In the row of its port, or `nil` when the button is more use there.
    fileprivate var portLine: StatusLine? {
        let line = statusLine
        switch status {
        case .refused, .stopped, .notRunning:
            return mayBeOpenToAnyone ? StatusLine(line, port: serverPort) : nil
        case .open where isForward: return .good("At \(address)")
        case .open, .closed: return isForward ? line : StatusLine(line, port: serverPort)
        case .checking where !mayBeOpenToAnyone:
            return .waiting(
                whoCanConnect == .notConfirmed
                    ? "Checking who can connect" : "Checking, not open yet")
        case .checking, .opening, .reconnecting:
            return mayBeOpenToAnyone ? StatusLine(line, port: serverPort) : line
        }
    }
}

extension StatusLine {
    fileprivate init(_ line: StatusLine, port: UInt16) {
        self.init("\(line.text), port \(port)", line.sign, line.tone)
    }
}

/// Forwarding a port by its number, for a server that cannot be scanned, and exposing one, for
/// when this Mac cannot be.
public struct ByNumber: Equatable, Sendable {
    enum Problem { case noTool, failed, mayMiss }

    static func mayMiss(_ what: String) -> String { "The scan of \(what) may not see every port." }

    public let title: String
    public let text: String
    public let sshText: [String]
    public static let serverPort = "Port on the server"
    public static let localPort = "Port on this Mac"
    public static let forward = "Forward"
    public static let expose = "Expose"
    /// Then the port on this Mac comes first, and the fields are the `expose…` ones of the input.
    public let isExpose: Bool
    public var confirm: String { isExpose ? Self.expose : Self.forward }
    public internal(set) var others: [Choice]
    public internal(set) var forwardIsDefault = false

    private let host: HostId

    init(
        _ host: RemoteHost, problem: Problem, sshText: [String], hostsProblem: FileProblem?
    ) {
        self.host = host.id
        self.sshText = sshText
        isExpose = false
        switch problem {
        case .noTool:
            title = "Cannot scan \(host.name.isolated)"
            text =
                "The server has none of the tools the scan needs (ss, netstat or lsof). Type the "
                + "number of the port you want."
            others = [Choice.hide(host.id, hostsProblem)]
        case .failed:
            title = "The scan of \(host.name.isolated) failed"
            text = "You can still type the number of the port you want."
            others = [Choice("Scan Again", .send(.scan(host.id)))]
        case .mayMiss:
            title = Self.mayMiss(host.name.isolated)
            text = "Type the number of the port you want."
            others = []
        }
    }

    init(exposingTo host: RemoteHost, problem: Problem, sshText: [String]) {
        self.host = host.id
        self.sshText = sshText
        isExpose = true
        let type =
            "Type the number of the port you want to expose to \(host.name.isolated). It is opened for the "
            + "server only. Leave the server port empty for the same number."
        switch problem {
        case .noTool:
            title = "Cannot scan this Mac"
            text = "The tool that lists open ports is missing. \(type)"
            others = []
        case .failed:
            title = "Cannot scan this Mac"
            text = "The tool that lists open ports failed. \(type)"
            others = [Choice("Try Again", .send(.scan(nil)))]
        case .mayMiss:
            title = Self.mayMiss("this Mac")
            text = type
            others = []
        }
    }

    /// `nil` when one of the two is not a port number.
    public func action(serverPort: String, localPort: String) -> DaemonAction? {
        // As `fwd expose` does: without a server port it is the same number.
        let server = isExpose && serverPort.isBlank ? localPort : serverPort
        guard let server = PortForm.port(server), let local = PortForm.port(localPort) else {
            return nil
        }
        guard isExpose else { return .forward(host, serverPort: server, localPort: local) }
        return .expose(host, localPort: local, serverPort: server, openTo: .serverOnly)
    }
}

extension Choice {
    fileprivate static func hide(_ host: HostId, _ problem: FileProblem?) -> Self {
        Self("Hide Host", .send(.hideHost(host, hidden: true)), why: problem?.hostsReason)
    }
}

extension HostTarget {
    /// The hosts that `jumpHost` goes through, as `jump_names` in `cli/src/ssh/settings.rs`.
    fileprivate var jumpNames: [String] {
        (jumpHost ?? "").split(separator: ",").map { jump in
            var host = Substring(jump)
            if host.hasPrefix("ssh://") { host = host.dropFirst(6) }
            if let at = host.lastIndex(of: "@") { host = host[host.index(after: at)...] }
            if host.hasPrefix("[") { return String(host.dropFirst().prefix { $0 != "]" }) }
            return String(host.prefix { $0 != ":" })
        }
    }
}

extension [Tunnel] {
    /// Open to anyone, then the other problems, then the rest, each in the order they came.
    var problemsFirst: [Tunnel] {
        filter(\.mayBeOpenToAnyone)
            + filter { !$0.mayBeOpenToAnyone && $0.isProblem }
            + filter { !$0.isProblem }
    }
}
