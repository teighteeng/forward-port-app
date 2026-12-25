import Foundation

/// The message fixtures as sample data, so every screen can be looked at without a server and
/// without a daemon. `fwd-install-app` copies them into the app.
public struct SampleData: Sendable {
    public struct Sample: Equatable, Sendable, Identifiable {
        public let file: String

        public var id: String { file }

        /// "state-open-to-anyone.json" reads "Open to anyone".
        public var title: String {
            let words = file.dropFirst(SampleData.prefix.count).dropLast(SampleData.suffix.count)
                .replacingOccurrences(of: "-", with: " ")
            return words.prefix(1).uppercased() + words.dropFirst()
        }
    }

    public static let menuTitle = "Sample Data"
    public static let leaveTitle = "Leave Sample Data"
    public static let banner = "Sample data. These hosts and tunnels are not real."

    /// "Now" in every fixture, in Unix seconds.
    static let now = 1_798_200_000
    /// This app in every fixture.
    static let clientId: ClientId = "c1"

    fileprivate static let prefix = "state-"
    fileprivate static let suffix = ".json"

    private let folder: URL
    public let samples: [Sample]

    /// The folder in the app.
    public static func folder(resources: URL) -> URL {
        resources.appendingPathComponent("SampleData", isDirectory: true)
    }

    /// Empty when the app was built without them.
    public init(folder: URL) {
        self.folder = folder
        let first = "state-main.json"
        let files = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        samples = files.filter { $0.hasPrefix(Self.prefix) && $0.hasSuffix(Self.suffix) }
            .sorted { ($0 == first ? 0 : 1, $0) < ($1 == first ? 0 : 1, $1) }
            .map(Sample.init)
    }

    /// `nil` when the file cannot be read.
    public func state(of sample: Sample) -> DaemonState? {
        guard let text = try? Data(contentsOf: folder.appendingPathComponent(sample.file)),
            case .state(let state) = try? Wire.read(text)
        else { return nil }
        return state
    }
}
