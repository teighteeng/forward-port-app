import Foundation

/// The part of the Mac check that must run inside the app; `macos/mac-check.sh` reads the
/// report. Goes away with the check itself.
public enum MacCheck {
    public static let title = "Mac check"
    public static let button = "Run Check"
    public static let waiting = "Click when Terminal asks for it."
    public static let finished = "Done. Go back to Terminal."

    public static func failed(_ error: any Error) -> String {
        if let error = error as? StartError {
            return "Could not start \(error.program) (error \(error.code))."
        }
        return "Could not write the report: \(error.localizedDescription)"
    }

    /// Harmless, and it ends by itself after 15 minutes.
    public static let helper = "/bin/sleep"
    public static let helperArguments = ["900"]

    /// `mac-check.sh` looks in the same place.
    public static func folder(home: String, bundleID: String) -> URL {
        URL(fileURLWithPath: home, isDirectory: true)
            .appendingPathComponent("Library/Caches/\(bundleID)/mac-check", isDirectory: true)
    }

    /// Starts the helper the way the daemon will be started, then writes `report.txt`.
    @discardableResult
    public static func run(
        folder: URL, build: String, environment: [String: String]
    ) throws -> Int32 {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let pid = try DaemonStarter.start(helper, helperArguments, environment: environment)
        let text = report(build: build, environment: environment, helperPID: pid)
        try text.write(
            to: folder.appendingPathComponent("report.txt"), atomically: true, encoding: .utf8)
        return pid
    }

    /// One `name=value` per line. Only these variables: others may hold secrets.
    static func report(build: String, environment: [String: String], helperPID: Int32) -> String {
        var lines = ["build=\(build)"]
        for name in ["PATH", "SSH_AUTH_SOCK", "SHELL"] {
            let value = environment[name].map { $0.replacingOccurrences(of: "\n", with: " ") }
            lines.append("\(name)=\(value ?? "(not set)")")
        }
        lines.append("helper_pid=\(helperPID)")
        return lines.joined(separator: "\n") + "\n"
    }
}
