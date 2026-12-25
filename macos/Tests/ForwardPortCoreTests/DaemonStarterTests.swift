import Foundation
import XCTest

@testable import ForwardPortCore

final class DaemonStarterTests: XCTestCase {
    private var folder = URL(fileURLWithPath: "/")

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("fwd-core-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: folder)
    }

    /// Runs a shell script through the starter and returns what it wrote to `$OUT`.
    private func output(of script: String) throws -> String {
        let out = folder.appendingPathComponent("out")
        try DaemonStarter.start(
            "/bin/sh", ["-c", "{ \(script); } >\"$OUT.part\" && mv \"$OUT.part\" \"$OUT\""],
            environment: ["OUT": out.path, "PATH": "/usr/bin:/bin", "MARK": "a b=c"])
        for _ in 0..<100 where !FileManager.default.fileExists(atPath: out.path) {
            usleep(50_000)
        }
        return try String(contentsOf: out, encoding: .utf8)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    func testPassesOnlyTheGivenEnvironment() throws {
        XCTAssertEqual(try output(of: "echo \"$MARK ${HOME-none}\""), "a b=c none")
    }

    func testHasNoInput() throws {
        XCTAssertEqual(try output(of: "cat; echo end"), "end")
    }

    func testRunsInItsOwnSession() throws {
        let pid = try DaemonStarter.start("/bin/sleep", ["30"], environment: [:])
        defer { kill(pid, SIGKILL) }
        XCTAssertEqual(getsid(pid), pid)
        XCTAssertEqual(getpgid(pid), pid)
    }

    /// The caller blocks SIGTERM, as a background thread does; the child must not.
    func testEndsOnATerminateSignalAndLeavesNoZombie() throws {
        var blocked = sigset_t()
        var before = sigset_t()
        sigemptyset(&blocked)
        sigaddset(&blocked, SIGTERM)
        pthread_sigmask(SIG_BLOCK, &blocked, &before)
        defer { pthread_sigmask(SIG_SETMASK, &before, nil) }

        let pid = try DaemonStarter.start("/bin/sleep", ["30"], environment: [:])
        defer { kill(pid, SIGKILL) }
        XCTAssertEqual(kill(pid, SIGTERM), 0)
        // An ended child that nobody collected would still accept signal 0.
        for _ in 0..<100 where kill(pid, 0) == 0 { usleep(20_000) }
        XCTAssertEqual(kill(pid, 0), -1)
    }

    func testReportsAMissingProgram() {
        XCTAssertThrowsError(try DaemonStarter.start("/no/such/program", [], environment: [:])) {
            XCTAssertEqual($0 as? StartError, StartError(program: "/no/such/program", code: ENOENT))
        }
    }

    func testMacCheckWritesTheReportAndStartsTheHelper() throws {
        let target = folder.appendingPathComponent("a/b", isDirectory: true)
        let pid = try MacCheck.run(
            folder: target, build: "42",
            environment: ["PATH": "/usr/bin:/bin", "TOKEN": "secret-marker"])
        defer { kill(pid, SIGKILL) }
        XCTAssertEqual(kill(pid, 0), 0)
        let report = try String(
            contentsOf: target.appendingPathComponent("report.txt"), encoding: .utf8)
        XCTAssertEqual(
            report,
            """
            build=42
            PATH=/usr/bin:/bin
            SSH_AUTH_SOCK=(not set)
            SHELL=(not set)
            helper_pid=\(pid)

            """)
    }
}
