/// What the host list shows. M1 has only made-up hosts; the daemon's list replaces them.
public struct HostList: Sendable {
    public struct Row: Identifiable, Sendable {
        public enum State: Sendable {
            case connected, reachable, unreachable, notChecked
        }

        public let name: String
        public let detail: String
        public let state: State

        public var id: String { name }

        public var stateText: String {
            switch state {
            case .connected: "Connected"
            case .reachable: "Reachable"
            case .unreachable: "Unreachable"
            case .notChecked: "Not checked"
            }
        }
    }

    public struct Section: Identifiable, Sendable {
        public let title: String
        public let rows: [Row]

        public var id: String { title }
    }

    public let notice: String
    public let sections: [Section]

    /// The design's sample hosts, plus one name long enough to be cut.
    public static let placeholder: HostList = {
        let others = [
            Row(name: "birch-web-1", detail: "deploy@198.51.100.11", state: .reachable),
            Row(name: "maple-db", detail: "Through edge-gate", state: .notChecked),
            Row(name: "old-wiki", detail: "root@198.51.100.80", state: .unreachable),
            Row(
                name: "northwind-production-eu-central-1-postgres-replica-02",
                detail: "svc-forwarding-readonly@replica-02.db.eu-central-1.northwind.example.com",
                state: .reachable),
        ]
        return HostList(
            notice: "These hosts are samples. This version cannot connect yet.",
            sections: [
                Section(
                    title: "Connected",
                    rows: [
                        Row(
                            name: "atlas-staging", detail: "3 tunnels: 5432, 6379, 3000",
                            state: .connected)
                    ]),
                Section(title: "Other hosts (\(others.count))", rows: others),
            ])
    }()
}
