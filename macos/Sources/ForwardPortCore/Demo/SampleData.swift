import Foundation

/// The message fixtures as sample data, so every screen can be looked at without a server and
/// without a daemon. `fwd-install-app` copies them into the app.
public struct SampleData: Sendable {
    public struct Sample: Equatable, Sendable, Identifiable {
        public let file: String

        public var id: String { file }

        /// "state-open-to-anyone.json" reads "Open to anyone".
        public var title: String {
            let words = file.drop { $0 != "-" }.dropFirst().dropLast(SampleData.suffix.count)
                .replacingOccurrences(of: "-", with: " ")
            return words.prefix(1).uppercased() + words.dropFirst()
        }
    }

    public static let menuTitle = "Sample Data"
    public static let loginsTitle = "Login Windows"
    public static let leaveTitle = "Leave Sample Data"
    public static let banner = "Sample data. These hosts and tunnels are not real."

    /// "Now" in every fixture, in Unix seconds.
    static let now = 1_798_200_000
    /// This app in every fixture.
    static let clientId: ClientId = "c1"

    fileprivate static let suffix = ".json"
    /// The state around a question.
    private static let loggingIn = "state-login-in-menu-bar.json"
    /// Not a file: the window of a login that has failed.
    private static let failed = Sample(file: "window-login-failed.json")

    private let folder: URL
    public let samples: [Sample]
    /// Each one is a question in a window of its own.
    public let logins: [Sample]

    /// The folder in the app.
    public static func folder(resources: URL) -> URL {
        resources.appendingPathComponent("SampleData", isDirectory: true)
    }

    /// Empty when the app was built without them.
    public init(folder: URL) {
        self.folder = folder
        let first = "state-main.json"
        let files = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        func all(_ kind: String) -> [Sample] {
            files.filter { $0.hasPrefix(kind) && $0.hasSuffix(Self.suffix) }
                .sorted { ($0 == first ? 0 : 1, $0) < ($1 == first ? 0 : 1, $1) }
                .map(Sample.init)
        }
        samples = all("state-")
        let prompts = all("prompt-")
        logins = prompts.isEmpty ? [] : prompts + [Self.failed]
    }

    /// `nil` when the file cannot be read.
    public func state(of sample: Sample) -> DaemonState? {
        if case .state(let state) = message(sample.file) { return state }
        guard let prompt = prompt(of: sample), case .state(var state) = message(Self.loggingIn)
        else { return nil }
        for index in state.hosts.indices {
            if state.hosts[index].id == prompt.hostId {
                state.hosts[index].connection =
                    sample == Self.failed
                    ? .failed(
                        .loginRefused,
                        sshText: ["\(prompt.loginUser)@\(prompt.loginHost): Permission denied."])
                    : .loggingIn(clientId: Self.clientId, client: .menuBar)
            } else if case .loggingIn = state.hosts[index].connection {
                state.hosts[index].connection = .notConnected
            }
        }
        return state
    }

    /// The question that belongs to a sample, if there is one.
    public func prompt(of sample: Sample) -> Prompt? {
        let file =
            switch sample.file {
            case Self.loggingIn: "prompt-key-passphrase.json"
            case Self.failed.file: "prompt-password-again.json"
            default: sample.file
            }
        guard case .prompt(let prompt) = message(file) else { return nil }
        return prompt
    }

    private func message(_ file: String) -> DaemonMessage? {
        (try? Data(contentsOf: folder.appendingPathComponent(file))).flatMap {
            try? Wire.read($0)
        }
    }
}
