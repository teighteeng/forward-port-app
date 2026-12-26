/// Everything the screens show, sent whole after every change. The names avoid the ones that
/// SwiftUI and Foundation use too: `State`, `Settings`, `Host`.
public struct DaemonState: Equatable, Sendable, Decodable {
    /// In the order of the SSH config, then the added ones. Hidden hosts are included.
    public var hosts: [RemoteHost]
    /// Of all hosts, running or saved. The host of each one is in `hosts`.
    public var tunnels: [Tunnel]
    public var localScan: Scan
    public var settings: DaemonSettings
    public var warnings: [DaemonWarning]
    /// While it is there, hosts cannot be added or hidden.
    public var hostsFileProblem: FileProblem?
    /// Only ever damaged: saved tunnels from a newer build are a warning.
    public var savedFileProblem: FileProblem?
    /// Then `settings` are the defaults.
    public var settingsFileProblem: FileProblem?

    public func host(_ id: HostId) -> RemoteHost? {
        hosts.first { $0.id == id }
    }

    public func tunnels(of id: HostId) -> [Tunnel] {
        tunnels.filter { $0.hostId == id }
    }
}

public struct DaemonSettings: Equatable, Sendable, Decodable {
    public var scanEverySeconds: Int
    public var autoReconnect: Bool
}

/// Why a file in the state folder cannot be used.
public enum FileProblem: String, Sendable, Decodable {
    case needsNewerBuild = "needs_newer_build"
    case damaged

    /// A value that this build does not know reads as damaged.
    public init(from decoder: any Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .damaged
    }
}

public enum DaemonWarning: Equatable, Sendable, Decodable {
    case localNetwork(hostIds: [HostId])
    case loginShell(LoginShellProblem)
    case savedTunnelsNeedNewerBuild

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "local_network": self = .localNetwork(hostIds: try object.value("hostIds"))
        case "login_shell": self = .loginShell(try object.value("problem"))
        case "saved_tunnels_need_newer_build": self = .savedTunnelsNeedNewerBuild
        default: throw object.unknownType
        }
    }
}

public enum LoginShellProblem: String, Sendable, Decodable {
    case timedOut = "timed_out"
    case failed
}

// Hosts

public struct RemoteHost: Equatable, Sendable, Identifiable, Decodable {
    public var id: HostId
    public var name: String
    public var source: HostSource
    /// Only for an added host: the SSH config has a host with this name too.
    public var alsoInSshConfig: Bool?
    public var hidden: Bool
    /// Missing when the settings are not read.
    public var target: HostTarget?
    public var reach: Reach
    public var connection: Connection
    /// ssh waits until somebody touches this security key. Only a notice.
    public var touchKey: String?
    public var scan: Scan
}

public enum HostSource: String, Sendable, Decodable {
    case sshConfig = "ssh_config"
    /// By hand in this program, so it can be removed.
    case added
}

public struct HostTarget: Equatable, Sendable, Decodable {
    public var user: String
    public var address: String
    public var port: UInt16
    public var jumpHost: String?
}

public enum Reach: String, Sendable, Decodable {
    case notChecked = "not_checked"
    case reachable, unreachable
}

public enum Connection: Equatable, Sendable, Decodable {
    case notConnected
    case connecting
    /// A question for the user is open at this client.
    case loggingIn(clientId: ClientId, client: ClientKind)
    case connected(responseMs: Int)
    case reconnecting(attempt: Int, cause: DropCause)
    case needsLogin
    /// It dropped and automatic reconnect is off.
    case dropped
    case failed(ConnectFailure, sshText: [String])
    case hostKeyChanged(KeyChange)

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "not_connected": self = .notConnected
        case "connecting": self = .connecting
        case "logging_in":
            self = .loggingIn(
                clientId: try object.value("clientId"), client: try object.value("client"))
        case "connected": self = .connected(responseMs: try object.value("responseMs"))
        case "reconnecting":
            self = .reconnecting(
                attempt: try object.value("attempt"), cause: try object.value("cause"))
        case "needs_login": self = .needsLogin
        case "dropped": self = .dropped
        case "failed":
            self = .failed(try object.value("reason"), sshText: try object.sshText)
        case "host_key_changed": self = .hostKeyChanged(try KeyChange(from: decoder))
        default: throw object.unknownType
        }
    }
}

public struct KeyChange: Equatable, Sendable, Decodable {
    public var keyType: String
    /// Missing when the saved key cannot be read.
    public var savedFingerprint: String?
    public var fingerprint: String
    /// Removes the saved key. Ready to paste into a shell, quotes included.
    public var removeCommand: String
    /// The jump host whose key it is. Missing when it is the key of the host itself.
    public var jumpHost: String?
}

public enum DropCause: String, Sendable, Decodable {
    case connectionLost = "connection_lost"
    case networkChanged = "network_changed"
    case wokeUp = "woke_up"
}

public enum ConnectFailure: String, Sendable, Decodable {
    case unreachable
    case portClosed = "port_closed"
    case nameNotFound = "name_not_found"
    case loginRefused = "login_refused"
    case hostKeyChanged = "host_key_changed"
    case other
}

// Scans

public enum Scan: Equatable, Sendable, Decodable {
    case notScanned
    /// The first one is running. A later one keeps the `done` before it.
    case scanning
    /// `scannedAt` is in Unix seconds, never a `Date`: Swift would read it as seconds since 2001.
    /// With `mayMissPorts`, a port that is not listed may still be there.
    case done(
        scannedAt: Int, ports: [ListeningPort], portsLeftOut: Int, mayMissPorts: Bool = false)
    /// The login works, but the server runs no commands.
    case noShell
    case noTool
    case failed(sshText: [String])

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "not_scanned": self = .notScanned
        case "scanning": self = .scanning
        case "done":
            self = .done(
                scannedAt: try object.value("scannedAt"), ports: try object.value("ports"),
                portsLeftOut: try object.value("portsLeftOut"),
                mayMissPorts: try object.optional("mayMissPorts") ?? false)
        case "no_shell": self = .noShell
        case "no_tool": self = .noTool
        case "failed": self = .failed(sshText: try object.sshText)
        default: throw object.unknownType
        }
    }
}

public struct ListeningPort: Equatable, Sendable, Decodable {
    public var port: UInt16
    public var addresses: [String]
    /// Missing when the login cannot see it.
    public var program: String?
    /// Only without `program`: what a well-known port usually is.
    public var usually: String?
    /// Belongs to the operating system: hidden until the user asks for it.
    public var system: Bool
    /// Another program has this port on an address that ssh prefers, so a tunnel to the port
    /// never leads to this one. Left out when false.
    public var notReached: Bool?
}

// Tunnels

public struct Tunnel: Equatable, Sendable, Identifiable, Decodable {
    public var id: TunnelId
    public var hostId: HostId
    public var direction: Direction
    public var localPort: UInt16
    public var serverPort: UInt16
    public var status: TunnelStatus
    public var answering: Answering
    /// On the server for a forward, on this Mac for an expose. Missing when not visible.
    public var program: String?
    /// Another program had the port when the user opened the tunnel.
    public var programBefore: String?
    public var saved: Bool
    public var autoReconnect: Bool
    public var startAtLogin: Bool
    public var needsLook: Bool
}

public enum Direction: Equatable, Sendable, Decodable {
    /// Like `ssh -L`. Only programs on this Mac can connect, always.
    case forward
    /// Like `ssh -R`.
    case expose(askedFor: OpenTo, whoCanConnect: WhoCanConnect)

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "forward": self = .forward
        case "expose":
            self = .expose(
                askedFor: try object.value("askedFor"),
                whoCanConnect: try object.value("whoCanConnect"))
        default: throw object.unknownType
        }
    }
}

public enum OpenTo: String, Sendable, Codable {
    case serverOnly = "server_only"
    case anyone
}

public enum WhoCanConnect: String, Sendable, Decodable {
    case nobody
    /// Confirmed by a scan.
    case serverOnly = "server_only"
    /// Open, and no scan has told for whom. Treat it as open to anyone.
    case notConfirmed = "not_confirmed"
    case anyone

    /// A value that this build does not know is open to anyone: never show less than the
    /// worst case.
    public init(from decoder: any Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .anyone
    }
}

public enum TunnelStatus: Equatable, Sendable, Decodable {
    case opening
    /// Before the port opens and once more right after: `whoCanConnect` tells which.
    case checking
    case open
    case reconnecting
    /// Kept closed until the user chooses.
    case closed(ClosedReason)
    case refused(Refusal, sshText: [String])
    /// The connection dropped and does not come back by itself; the host says why.
    case stopped
    /// Saved only.
    case notRunning

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "opening": self = .opening
        case "checking": self = .checking
        case "open": self = .open
        case "reconnecting": self = .reconnecting
        case "closed": self = .closed(try object.value("reason"))
        case "refused":
            self = .refused(try object.value("reason"), sshText: try object.sshText)
        case "stopped": self = .stopped
        case "not_running": self = .notRunning
        default: throw object.unknownType
        }
    }
}

public enum Answering: String, Sendable, Decodable {
    case yes, no
    case notChecked = "not_checked"
}

public enum ClosedReason: Equatable, Sendable, Decodable {
    case wouldOpenToAnyone
    case cannotTell(CannotTell)
    /// The real port was open to anyone after all. It was closed at once.
    case openedToAnyone
    /// Another program took the local port of a tunnel open to anyone.
    case programChanged

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "would_open_to_anyone": self = .wouldOpenToAnyone
        case "cannot_tell": self = .cannotTell(try object.value("cause"))
        case "opened_to_anyone": self = .openedToAnyone
        case "program_changed": self = .programChanged
        default: throw object.unknownType
        }
    }
}

public enum CannotTell: String, Sendable, Decodable {
    /// The server has no scan tool or no shell.
    case noScan = "no_scan"
    case unclearScan = "unclear_scan"
}

public enum Refusal: Equatable, Sendable, Decodable {
    case localPortTaken(usedBy: PortUser, freePort: UInt16?)
    case localPortNeedsAdmin(freePort: UInt16?)
    case serverPortTaken(usedBy: PortUser)
    case serverPortNeedsRoot
    /// The server said no without a reason.
    case serverSaidNo
    /// Only ssh's own text says more.
    case other

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "local_port_taken":
            self = .localPortTaken(
                usedBy: try object.value("usedBy"), freePort: try object.optional("freePort"))
        case "local_port_needs_admin":
            self = .localPortNeedsAdmin(freePort: try object.optional("freePort"))
        case "server_port_taken": self = .serverPortTaken(usedBy: try object.value("usedBy"))
        case "server_port_needs_root": self = .serverPortNeedsRoot
        case "server_said_no": self = .serverSaidNo
        case "other": self = .other
        default: throw object.unknownType
        }
    }
}

public enum PortUser: Equatable, Sendable, Decodable {
    case tunnel(TunnelId)
    /// The name is missing when it is not visible.
    case program(String?)

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "tunnel": self = .tunnel(try object.value("tunnelId"))
        case "program": self = .program(try object.optional("name"))
        default: throw object.unknownType
        }
    }
}
