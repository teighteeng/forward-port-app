import Foundation

/// Where the app finds the daemon: the program inside the app, and the state folder that it
/// shares with the terminal version.
public struct DaemonPlace: Equatable, Sendable {
    /// Also the name in `cli/Cargo.toml`.
    static let name = "fwd"

    public var program: String
    public var stateFolder: String

    public init(program: String, stateFolder: String) {
        self.program = program
        self.stateFolder = stateFolder
    }

    /// The same folder as in `cli/src/paths.rs`.
    public init(app: URL, home: String) {
        program = app.appendingPathComponent("Contents/Helpers/\(Self.name)").path
        stateFolder = home + "/.local/state/" + Self.name
    }

    var socket: String { stateFolder + "/daemon.sock" }
    var arguments: [String] { ["--state-dir", stateFolder, "daemon"] }
}
