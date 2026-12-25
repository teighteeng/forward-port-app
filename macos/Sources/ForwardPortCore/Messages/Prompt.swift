/// A question for the user during a login. A new one for the same action replaces the one
/// before it, and the reply to the action closes it.
public struct Prompt: Equatable, Sendable, Identifiable, Decodable {
    public var id: PromptId
    public var actionId: ActionId
    /// The host the user wants to reach.
    public var hostId: HostId
    /// Where this login goes, and as whom: the host itself, or its jump host.
    public var loginHost: String
    public var loginUser: String
    /// Another ssh asks. Then `loginHost` is only the host on whose way it runs, and nobody
    /// knows which server gets the answer.
    public var fromProxyCommand: Bool?
    public var wrongAnswer: Bool
    public var question: Question
}

public enum Question: Equatable, Sendable, Decodable {
    /// ssh on this Mac needs the passphrase of this key.
    case keyPassphrase(keyFile: String)
    /// ssh's own question for the password of the login user.
    case password
    case newHostKey(NewHostKey)
    /// The server may have written it, so it can imitate any other question.
    case serverSays([String])

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "key_passphrase": self = .keyPassphrase(keyFile: try object.value("keyFile"))
        case "password": self = .password
        case "new_host_key": self = .newHostKey(try NewHostKey(from: decoder))
        case "server_says": self = .serverSays(try object.value("serverText"))
        default: throw object.unknownType
        }
    }
}

public struct NewHostKey: Equatable, Sendable, Decodable {
    /// As ssh names it: `192.0.2.17`, or `[203.0.113.5]:2222`.
    public var address: String
    public var keyType: String
    public var fingerprint: String
    public var knownHostsFile: String
}

public enum Answer: Equatable, Sendable, Encodable {
    /// To every question except a new host key.
    case text(Secret)
    case trustHostKey
    /// Ends the login.
    case cancel

    public func encode(to encoder: any Encoder) throws {
        var object = encoder.container(keyedBy: Key.self)
        switch self {
        case .text(let secret):
            try object.encode("text", forKey: "type")
            try object.encode(secret.reveal(), forKey: "text")
        case .trustHostKey: try object.encode("trust_host_key", forKey: "type")
        case .cancel: try object.encode("cancel", forKey: "type")
        }
    }
}

/// What the user typed for a login. It prints as hidden, also inside another value, and it is
/// not `Encodable`, so it cannot become part of anything else that is saved or sent.
public struct Secret: Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible,
    CustomReflectable
{
    private let text: String

    public init(_ typed: String) { text = typed }

    /// The text itself. Never for a log, a file, an argument or an error message.
    func reveal() -> String { text }

    public var description: String { "Secret(hidden)" }
    public var debugDescription: String { description }
    /// For `dump`, which looks inside.
    public var customMirror: Mirror { Mirror(self, children: []) }
}
