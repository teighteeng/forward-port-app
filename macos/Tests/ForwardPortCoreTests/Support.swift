import Foundation
import XCTest

@testable import ForwardPortCore

/// The message fixtures that the Rust side writes, see `fixtures/README.md`.
enum Fixtures {
    static let folder = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .appendingPathComponent("../../../fixtures", isDirectory: true).standardizedFileURL

    /// "Now" in all of them.
    static let now = 1_798_200_000

    struct Step {
        let file: String
        let from: String
        let to: String
        let message: [String: Any]

        func daemonMessage() throws -> DaemonMessage {
            try Wire.read(try JSONSerialization.data(withJSONObject: message))
        }
    }

    static func names() throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: folder.path)
            .filter { $0.hasSuffix(".json") }.map { String($0.dropLast(5)) }.sorted()
    }

    static func data(_ name: String) throws -> Data {
        try Data(contentsOf: folder.appendingPathComponent(name + ".json"))
    }

    static func json(_ name: String) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: data(name)) as? [String: Any])
    }

    /// The messages of a conversation, without the steps where someone leaves.
    static func steps(_ name: String) throws -> [Step] {
        let steps = try XCTUnwrap(json(name)["steps"] as? [[String: Any]], name)
        return try steps.filter { $0["type"] as? String == "message" }.map {
            Step(
                file: name, from: try XCTUnwrap($0["from"] as? String),
                to: try XCTUnwrap($0["to"] as? String),
                message: try XCTUnwrap($0["message"] as? [String: Any]))
        }
    }

    static func conversations() throws -> [String] {
        try names().filter { $0.hasPrefix("flow-") || $0.hasPrefix("list-") }
    }

    static func state(_ name: String) throws -> DaemonState {
        guard case .state(let state) = try Wire.read(data(name)) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return state
    }

    static func states() throws -> [(name: String, state: DaemonState)] {
        try names().filter { $0.hasPrefix("state-") }.map { ($0, try state($0)) }
    }

    /// The first reply to this action in a fixture that is a single reply.
    static func error(_ name: String) throws -> (ActionError, [String]) {
        guard case .reply(_, .failed(let error, let text)) = try Wire.read(data(name)) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return (error, text)
    }
}

/// A folder that goes away with the test. Its path is short, because a socket's path must be.
func shortFolder(_ test: XCTestCase) throws -> URL {
    let folder = FileManager.default.temporaryDirectory
        .appendingPathComponent("fwd-\(UUID().uuidString.prefix(8))", isDirectory: true)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    test.addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
    return folder
}

extension DaemonState {
    /// The state with one tunnel changed.
    func changing(_ id: TunnelId, _ change: (inout Tunnel) -> Void) -> DaemonState {
        var state = self
        guard let index = tunnels.firstIndex(where: { $0.id == id }) else { return self }
        change(&state.tunnels[index])
        return state
    }

    func changing(_ id: HostId, _ change: (inout RemoteHost) -> Void) -> DaemonState {
        var state = self
        guard let index = hosts.firstIndex(where: { $0.id == id }) else { return self }
        change(&state.hosts[index])
        return state
    }
}

extension String {
    /// Without the marks that keep the direction of a name.
    var plain: String {
        let marks: Set<Unicode.Scalar> = ["\u{2068}", "\u{2069}"]
        return String(String.UnicodeScalarView(unicodeScalars.filter { !marks.contains($0) }))
    }
}
