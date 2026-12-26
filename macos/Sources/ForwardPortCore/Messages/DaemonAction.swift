/// What the app asks the daemon to do. `cli/src/proto/action.rs` says what each one means.
public enum DaemonAction: Equatable, Sendable, Encodable {
    case connect(HostId)
    case disconnect(HostId)
    /// The app now shows this host, or none. It does not connect. Which hosts can be reached is
    /// only checked while a client says `showsList`.
    case showHost(HostId?, showsList: Bool = false)
    case scan(HostId?)
    case forward(HostId, serverPort: UInt16, localPort: UInt16)
    /// `program` only with `anyone`: what the user was shown on the local port.
    case expose(
        HostId, localPort: UInt16, serverPort: UInt16, openTo: OpenTo, program: ShownProgram? = nil)
    case start(TunnelId)
    case stop(TunnelId)
    case allowAnyone(TunnelId, program: ShownProgram? = nil)
    /// The local port of a forward, the server's of an expose.
    case changePort(TunnelId, port: UInt16)
    /// `saved: false` on a tunnel that is not running removes it.
    case changeTunnel(
        TunnelId, saved: Bool? = nil, autoReconnect: Bool? = nil, startAtLogin: Bool? = nil)
    case addHost(NewHost)
    case removeHost(HostId)
    case hideHost(HostId, hidden: Bool)
    case changeSettings(scanEverySeconds: Int? = nil, autoReconnect: Bool? = nil)
    case stopAll
    case checkConnections(CheckCause)
    case reportEnvironment(path: String?, sshAuthSock: String?)

    public func encode(to encoder: any Encoder) throws {
        var object = encoder.container(keyedBy: Key.self)
        func type(_ name: String) throws { try object.encode(name, forKey: "type") }
        // A field without a value is left out, never `null`.
        func put(_ key: Key, _ value: (some Encodable)?) throws {
            try object.encodeIfPresent(value, forKey: key)
        }
        switch self {
        case .connect(let host):
            try type("connect")
            try put("hostId", host)
        case .disconnect(let host):
            try type("disconnect")
            try put("hostId", host)
        case .showHost(let host, let showsList):
            try type("show_host")
            try put("hostId", host)
            // Missing counts as no.
            try put("showsList", showsList ? true : nil)
        case .scan(let host):
            try type("scan")
            try put("hostId", host)
        case .forward(let host, let serverPort, let localPort):
            try type("forward")
            try put("hostId", host)
            try put("serverPort", serverPort)
            try put("localPort", localPort)
        case .expose(let host, let localPort, let serverPort, let openTo, let program):
            try type("expose")
            try put("hostId", host)
            try put("localPort", localPort)
            try put("serverPort", serverPort)
            try put("openTo", openTo)
            try put("program", program)
        case .start(let tunnel):
            try type("start")
            try put("tunnelId", tunnel)
        case .stop(let tunnel):
            try type("stop")
            try put("tunnelId", tunnel)
        case .allowAnyone(let tunnel, let program):
            try type("allow_anyone")
            try put("tunnelId", tunnel)
            try put("program", program)
        case .changePort(let tunnel, let port):
            try type("change_port")
            try put("tunnelId", tunnel)
            try put("port", port)
        case .changeTunnel(let tunnel, let saved, let autoReconnect, let startAtLogin):
            try type("change_tunnel")
            try put("tunnelId", tunnel)
            try put("saved", saved)
            try put("autoReconnect", autoReconnect)
            try put("startAtLogin", startAtLogin)
        case .addHost(let host):
            try type("add_host")
            try host.encode(to: encoder)
        case .removeHost(let host):
            try type("remove_host")
            try put("hostId", host)
        case .hideHost(let host, let hidden):
            try type("hide_host")
            try put("hostId", host)
            try put("hidden", hidden)
        case .changeSettings(let scanEverySeconds, let autoReconnect):
            try type("change_settings")
            try put("scanEverySeconds", scanEverySeconds)
            try put("autoReconnect", autoReconnect)
        case .stopAll:
            try type("stop_all")
        case .checkConnections(let cause):
            try type("check_connections")
            try put("cause", cause)
        case .reportEnvironment(let path, let sshAuthSock):
            try type("report_environment")
            try put("path", path)
            try put("sshAuthSock", sshAuthSock)
        }
    }
}

/// A program as the user saw it. Without a name when the name is not visible. No value at all
/// says that nothing listens: then the daemon opens for whatever comes.
public struct ShownProgram: Hashable, Sendable, Encodable {
    public var name: String?

    public init(name: String? = nil) {
        self.name = name
    }
}

/// Never written to the user's SSH config.
public struct NewHost: Equatable, Sendable, Encodable {
    public var name: String
    public var address: String
    public var port: UInt16
    public var user: String
    public var keyFile: String?
    /// The name of another host.
    public var jumpHost: String?

    public init(
        name: String, address: String, port: UInt16, user: String, keyFile: String? = nil,
        jumpHost: String? = nil
    ) {
        self.name = name
        self.address = address
        self.port = port
        self.user = user
        self.keyFile = keyFile
        self.jumpHost = jumpHost
    }
}

public enum CheckCause: String, Sendable, Encodable {
    case networkChanged = "network_changed"
    case wokeUp = "woke_up"
}
