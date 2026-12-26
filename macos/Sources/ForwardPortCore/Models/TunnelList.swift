/// The Tunnels screen: running and saved ones of all hosts, or of one.
public struct TunnelList: Equatable, Sendable {
    public struct Section: Equatable, Sendable, Identifiable {
        public let title: String
        public let rows: [TunnelRow]

        public var id: String { title }
    }

    public struct Scope: Equatable, Sendable, Identifiable {
        public let host: HostId?
        public let title: String

        public var id: HostId? { host }
    }

    public static let title = "Tunnels"
    public static let scopeLabel = "Show tunnels for"
    public static let filterHint = "Filter by port, program or host"

    /// The entries of the menu at the top.
    public let scopes: [Scope]
    public let scope: Scope
    /// Above the sections: these tunnels are set to start at login and will not.
    public let loginHint: Banner?
    public let sections: [Section]
    public let message: Message?

    public init(
        _ state: DaemonState, host: HostId? = nil, filter: String = "",
        accepted: Set<ProgramChange> = [], form: PortForm? = nil, loginItem: LoginItem? = nil
    ) {
        let all = Scope(host: nil, title: "All Hosts")
        scopes =
            [all]
            + state.hosts.filter { $0.id == host || !state.tunnels(of: $0.id).isEmpty }
            .map { Scope(host: $0.id, title: $0.name) }
        // A host that left the list takes its scope along.
        let scope = scopes.first { $0.host == host } ?? all
        self.scope = scope

        let inScope = state.tunnels.filter { scope.host == nil || $0.hostId == scope.host }
        let shown = inScope.filter { tunnel in
            filter.matches(anyOf: [
                "\(tunnel.localPort)", "\(tunnel.serverPort)", tunnel.program,
                state.host(tunnel.hostId)?.name,
            ])
        }
        var returnKey = ReturnKey(isTaken: form != nil || !filter.isBlank)
        func section(_ title: String, _ tunnels: [Tunnel]) -> Section? {
            tunnels.isEmpty
                ? nil
                : Section(
                    title: "\(title) (\(tunnels.count))",
                    rows: tunnels.map {
                        TunnelRow(
                            $0, in: state, accepted: accepted, form: form,
                            loginItem: loginItem, returnKey: &returnKey)
                    })
        }
        loginHint = loginItem?.hint(shown)
        sections = [
            section("Needs a look", shown.filter(\.isProblem).problemsFirst),
            section("Active", shown.filter { !$0.isProblem && $0.isActive }),
            section("Saved, not running", shown.filter { !$0.isProblem && !$0.isActive }),
        ].compactMap { $0 }

        if !shown.isEmpty {
            message = nil
        } else if !inScope.isEmpty {
            message = Message(
                "No match for “\(filter)”",
                "The filter looks at port numbers, program names and host names.",
                [Choice("Clear Filter", .clearFilter)])
        } else if let id = scope.host {
            message = Message(
                "No tunnels to \(scope.title.isolated)", "Forward one of its ports to start one.",
                [Choice("Open the Host", .showHost(id))])
        } else {
            message = Message(
                "No tunnels yet",
                "Pick a host, then forward one of its ports. Tunnels you save stay here after "
                    + "they stop.", [Choice("Choose a Host", .showHosts)])
        }
    }
}
