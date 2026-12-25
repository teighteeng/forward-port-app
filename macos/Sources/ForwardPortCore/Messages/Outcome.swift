/// How an action ended.
public enum Outcome: Equatable, Sendable, Decodable {
    /// With the tunnel the action made or changed, or the host it added.
    case done(tunnelId: TunnelId?, hostId: HostId?)
    case failed(ActionError, sshText: [String])

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "done":
            self = .done(
                tunnelId: try object.optional("tunnelId"), hostId: try object.optional("hostId"))
        case "failed": self = .failed(try object.value("error"), sshText: try object.sshText)
        default: throw object.unknownType
        }
    }
}

public enum ActionError: Equatable, Sendable, Decodable {
    /// Without a tunnel it is not in the list either.
    case refused(Refusal, tunnelId: TunnelId?)
    /// Nothing is open until the user chooses. Without a tunnel: ask, then send `expose` again
    /// with `anyone`.
    case closed(ClosedReason, tunnelId: TunnelId?)
    case notConnected(ConnectFailure)
    /// `timedOut`: nobody answered, and nobody cancelled either.
    case loginCancelled(timedOut: Bool = false)
    case loginElsewhere(clientId: ClientId, client: ClientKind)
    case needsLogin
    case notFound
    case notPossible
    case invalidValue(HostField, ValueProblem)
    /// The state folder cannot be written, so nothing was done.
    case cannotSave
    case other

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "refused":
            self = .refused(try object.value("reason"), tunnelId: try object.optional("tunnelId"))
        case "closed":
            self = .closed(try object.value("reason"), tunnelId: try object.optional("tunnelId"))
        case "not_connected": self = .notConnected(try object.value("reason"))
        case "login_cancelled":
            self = .loginCancelled(timedOut: try object.optional("timedOut") ?? false)
        case "login_elsewhere":
            self = .loginElsewhere(
                clientId: try object.value("clientId"), client: try object.value("client"))
        case "needs_login": self = .needsLogin
        case "not_found": self = .notFound
        case "not_possible": self = .notPossible
        case "invalid_value":
            self = .invalidValue(try object.value("field"), try object.value("problem"))
        case "cannot_save": self = .cannotSave
        case "other": self = .other
        default: throw object.unknownType
        }
    }
}

/// A field of `add_host` or `change_settings`.
public enum HostField: String, Sendable, Decodable {
    case name, address, port, user
    case keyFile = "key_file"
    case jumpHost = "jump_host"
    case scanEverySeconds = "scan_every_seconds"
}

public enum ValueProblem: String, Sendable, Decodable {
    case empty, taken
    case notFound = "not_found"
    case notAllowed = "not_allowed"
}
