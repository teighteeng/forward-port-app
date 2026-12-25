import Foundation

/// The messages of `src/proto/` in Swift. The rules for change are at the top of its `mod.rs`;
/// `tests/fixtures/` holds an example of every message, and the tests read them all.
public enum Wire {
    /// Raised by the Rust side for every change that an older reader cannot take.
    public static let protocolNumber = 1

    /// In bytes, the newline included.
    static let maxLine = 4 * 1024 * 1024

    static func read(_ line: Data) throws -> DaemonMessage {
        try decoder().decode(DaemonMessage.self, from: line)
    }

    /// The message as one line, with its newline.
    static func line(_ message: ClientMessage) throws -> Data {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        return try encoder.encode(message) + [UInt8(ascii: "\n")]
    }

    /// Turns `host_id` into `hostId`, so no property may be called `hostID`.
    static func decoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }
}

/// What the app sends.
public enum ClientMessage: Equatable, Sendable, Encodable {
    case hello(Hello)
    case action(id: ActionId, DaemonAction)
    case answer(promptId: PromptId, Answer)

    public func encode(to encoder: any Encoder) throws {
        var object = encoder.container(keyedBy: Key.self)
        switch self {
        case .hello(let hello):
            try object.encode("hello", forKey: "type")
            try hello.encode(to: encoder)
        case .action(let id, let action):
            try object.encode("action", forKey: "type")
            try object.encode(id, forKey: "id")
            try object.encode(action, forKey: "action")
        case .answer(let promptId, let answer):
            try object.encode("answer", forKey: "type")
            try object.encode(promptId, forKey: "promptId")
            try object.encode(answer, forKey: "answer")
        }
    }
}

/// What the daemon sends to the app.
public enum DaemonMessage: Equatable, Sendable, Decodable {
    case welcome(Welcome)
    case state(DaemonState)
    case reply(id: ActionId, Outcome)
    case prompt(Prompt)
    case closing(ClosingReason)

    public init(from decoder: any Decoder) throws {
        let object = try TypedObject(decoder)
        switch object.type {
        case "welcome": self = .welcome(try Welcome(from: decoder))
        case "state": self = .state(try DaemonState(from: decoder))
        case "reply": self = .reply(id: try object.value("id"), try object.value("outcome"))
        case "prompt": self = .prompt(try Prompt(from: decoder))
        case "closing": self = .closing(try object.value("reason"))
        default: throw object.unknownType
        }
    }
}

public enum ClosingReason: String, Sendable, Decodable {
    /// A newer build takes over: connect again, but do not start a daemon.
    case handover
    case stopping
    case badMessage = "bad_message"
    case lineTooLong = "line_too_long"
    /// Connecting again does not help until something is smaller.
    case stateTooLong = "state_too_long"
}

// The first message in each direction. Builds of different ages read these.

public struct Hello: Equatable, Sendable, Encodable {
    public var `protocol` = Wire.protocolNumber
    /// The later one is newer; 0 never counts as newer.
    public var build: UInt64
    public var client = ClientKind.menuBar
    /// The app's copy of the program always is the daemon, so a newer app replaces it.
    public var canTakeOver = true
}

public enum ClientKind: String, Sendable, Codable {
    case tui
    case menuBar = "menu_bar"
    case command

    /// A kind that this build does not know counts as a command.
    public init(from decoder: any Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .command
    }
}

public struct Welcome: Equatable, Sendable, Decodable {
    /// The daemon's own numbers.
    public var `protocol`: Int
    public var build: UInt64
    /// Who this app is in the state, for example as the holder of a login.
    public var clientId: ClientId
    public var verdict: Verdict
}

public enum Verdict: String, Sendable, Decodable {
    case accepted
    /// This app is newer: the daemon ends, and the app starts its own.
    case handingOver = "handing_over"
    /// The same, once an open login has ended.
    case handoverWaiting = "handover_waiting"
    case updateNeeded = "update_needed"

    /// A verdict that this build does not know means that it is too old.
    public init(from decoder: any Decoder) throws {
        self =
            Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .updateNeeded
    }
}

// Ids: strings that mean nothing by themselves.

public protocol MessageId: RawRepresentable, Hashable, Sendable, Codable,
    ExpressibleByStringLiteral
where RawValue == String {
    init(rawValue: String)
}

extension MessageId {
    public init(stringLiteral value: String) { self.init(rawValue: value) }
}

public struct ClientId: MessageId {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
}

public struct ActionId: MessageId {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
}

public struct PromptId: MessageId {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
}

public struct HostId: MessageId {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
}

public struct TunnelId: MessageId {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
}

// Reading and writing objects with a "type". Swift's own enum coding uses another form.

struct Key: CodingKey, ExpressibleByStringLiteral {
    let stringValue: String
    var intValue: Int? { nil }

    init(stringValue: String) { self.stringValue = stringValue }
    init(stringLiteral value: String) { stringValue = value }
    init?(intValue: Int) { nil }
}

/// Names are in the form after `convertFromSnakeCase`: `hostId`, not `host_id`.
struct TypedObject {
    let type: String
    private let object: KeyedDecodingContainer<Key>

    init(_ decoder: any Decoder) throws {
        object = try decoder.container(keyedBy: Key.self)
        type = try object.decode(String.self, forKey: "type")
    }

    func value<T: Decodable>(_ key: Key) throws -> T {
        try object.decode(T.self, forKey: key)
    }

    func optional<T: Decodable>(_ key: Key) throws -> T? {
        try object.decodeIfPresent(T.self, forKey: key)
    }

    /// Left out when ssh wrote nothing.
    var sshText: [String] {
        get throws { try optional("sshText") ?? [] }
    }

    var unknownType: DecodingError {
        .dataCorruptedError(forKey: "type", in: object, debugDescription: "unknown type")
    }
}
