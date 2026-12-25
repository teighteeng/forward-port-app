import Foundation
import XCTest

@testable import ForwardPortCore

/// Against a real daemon. `macos/test-live.sh` starts one and sets these variables; without
/// them the test is skipped.
final class LiveTests: XCTestCase {
    private struct Daemon {
        let socket: String
        let build: UInt64
        /// The script starts a daemon when this file appears.
        let startFile: String
    }

    private func daemon() throws -> Daemon {
        let environment = ProcessInfo.processInfo.environment
        guard let folder = environment["FWD_LIVE_STATE"] else {
            throw XCTSkip("needs macos/test-live.sh")
        }
        return Daemon(
            socket: folder + "/daemon.sock",
            build: try XCTUnwrap(environment["FWD_LIVE_BUILD"].flatMap(UInt64.init)),
            startFile: try XCTUnwrap(environment["FWD_LIVE_START"]))
    }

    private func client(
        _ daemon: Daemon, build: UInt64, start: @escaping @Sendable () -> Void
    ) -> DaemonClient {
        let client = DaemonClient(
            socketPath: daemon.socket, build: build, environment: ["PATH": "/usr/bin:/bin"]
        ) {
            start()
            return StartedDaemon()
        }
        addTeardownBlock { client.close() }
        return client
    }

    /// The next event that `match` accepts. Fails when the stream ends first.
    private func next(
        _ events: inout AsyncStream<DaemonClient.Event>.Iterator, _ what: String,
        _ match: (DaemonClient.Event) -> Bool
    ) async throws {
        while let event = await events.next() {
            if match(event) { return }
            if case .link(.updateNeeded) = event { return XCTFail("\(event) before \(what)") }
        }
        XCTFail("ended before \(what)")
    }

    private func isConnected(_ event: DaemonClient.Event) -> Bool {
        if case .link(.connected) = event { true } else { false }
    }

    private func isState(_ event: DaemonClient.Event) -> Bool {
        if case .state = event { true } else { false }
    }

    func testARealDaemon() async throws {
        let daemon = try daemon()
        let limit = Task {
            try await Task.sleep(nanoseconds: 40_000_000_000)
            fatalError("the real daemon did not answer in time")
        }
        defer { limit.cancel() }

        let starts = Box(0)
        let old = client(daemon, build: daemon.build) { starts.change { $0 += 1 } }
        var events = old.events.makeAsyncIterator()
        old.open()
        try await next(&events, "welcome", isConnected)
        try await next(&events, "state", isState)

        // `forward` to a host that does not exist: it is read, and refused by name.
        let id = try XCTUnwrap(old.send(.forward("no-such-host", serverPort: 1, localPort: 1)))
        try await next(&events, "a reply") { event in
            guard case .reply(id, let outcome) = event else { return false }
            print("live: the daemon replied \(outcome)")
            return true
        }

        // What the settings, Add Host and a wake send. The daemon has to read it, and whatever it
        // answers must have words.
        let state = try Fixtures.state("state-main")
        let host = NewHost(name: "", address: "", port: 22, user: "", jumpHost: "no-such-host")
        for action in [
            DaemonAction.changeSettings(scanEverySeconds: 30),
            .changeSettings(autoReconnect: false), .addHost(host),
            .hideHost("no-such-host", hidden: false), .checkConnections(.wokeUp),
        ] {
            let id = try XCTUnwrap(old.send(action))
            try await next(&events, "a reply") { event in
                guard case .reply(id, let outcome) = event else { return false }
                var words = "done"
                if case .failed(let error, let text) = outcome {
                    let notice = Notice(error, sshText: text, to: action, in: state)
                    words = notice?.text ?? "no words"
                    XCTAssertNotNil(notice, "\(action)")
                }
                print("live: \(action): \(words)")
                return true
            }
        }

        // A newer app takes over: it alone starts the next daemon, the older one waits.
        let startFile = daemon.startFile
        let newerStarts = Box(0)
        let newer = client(daemon, build: daemon.build + 1) {
            newerStarts.change { $0 += 1 }
            _ = FileManager.default.createFile(atPath: startFile, contents: nil)
        }
        newer.open()
        try await next(&events, "the handover") { $0 == .link(.reconnecting(.handover)) }
        for _ in 0..<500 where newerStarts.value == 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        // The next daemon has the same build again, so it must not meet the newer app.
        newer.close()
        try await next(&events, "welcome of the next daemon", isConnected)
        try await next(&events, "its state", isState)
        XCTAssertEqual(newerStarts.value, 1)
        XCTAssertEqual(starts.value, 0)
    }
}
