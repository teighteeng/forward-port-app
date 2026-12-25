import Foundation
import XCTest

@testable import ForwardPortCore

final class ClientTests: XCTestCase {
    private var path = ""

    private static let welcome =
        #"{"type":"welcome","protocol":1,"build":5,"client_id":"c1","verdict":"accepted"}"#
    private static let handingOver =
        #"{"type":"welcome","protocol":1,"build":5,"client_id":"c1","verdict":"handing_over"}"#
    private static func closing(_ reason: String) -> String {
        #"{"type":"closing","reason":"\#(reason)"}"#
    }
    private static let state: String = {
        #"{"type":"state","hosts":[],"tunnels":[],"local_scan":{"type":"not_scanned"},"#
            + #""settings":{"scan_every_seconds":10,"auto_reconnect":true},"warnings":[]}"#
    }()

    override func setUpWithError() throws {
        path = try shortFolder(self).appendingPathComponent("d.sock").path
    }

    private func client(
        _ limits: DaemonClient.Limits = .init(start: 3, welcome: 2, short: 0, pause: 0.01),
        start: @escaping @Sendable () throws -> StartedDaemon = {
            XCTFail("started a daemon")
            return StartedDaemon()
        }
    ) -> DaemonClient {
        let client = DaemonClient(
            socketPath: path, build: 77,
            environment: ["PATH": "/bin", "SSH_AUTH_SOCK": "/agent", "TOKEN": "secret-marker"],
            limits: limits, start: start)
        addTeardownBlock { client.close() }
        return client
    }

    /// Opens the client and collects events until one of them is `last`, or the stream ends.
    private func events(
        _ client: DaemonClient, until last: DaemonClient.Event? = nil
    ) async -> [DaemonClient.Event] {
        client.open()
        let limit = Task {
            try await Task.sleep(nanoseconds: 10_000_000_000)
            XCTFail("the client did not get that far")
            client.close()
        }
        defer { limit.cancel() }
        var events: [DaemonClient.Event] = []
        for await event in client.events {
            events.append(event)
            if event == last { break }
        }
        return events
    }

    private static let accepted = DaemonClient.Event.link(.connected("c1"))
    private static var emptyState: DaemonClient.Event {
        get throws {
            guard case .state(let state) = try Wire.read(Data(state.utf8)) else {
                throw CocoaError(.coderReadCorrupt)
            }
            return .state(state)
        }
    }

    func testSaysHelloThenReportsTheEnvironmentOnceThenActs() async throws {
        let heard = Box<[NSDictionary]>([])
        let daemon = try FakeDaemon(path) { peer, _ in
            heard.change { $0.append(peer.read()) }
            peer.send(Self.welcome)
            peer.send(Self.state)
            for _ in 0..<2 { heard.change { $0.append(peer.read()) } }
            peer.send(#"{"type":"reply","id":"a2","outcome":{"type":"done"}}"#)
            peer.waitForEnd()
        }
        defer { daemon.stop() }
        let client = client()
        XCTAssertNil(client.send(.stopAll), "there is no connection yet")
        let first = await events(client, until: try Self.emptyState)
        XCTAssertEqual(first, [.link(.starting), Self.accepted, try Self.emptyState])
        XCTAssertEqual(client.send(.connect("h1")), "a2")
        let reply = DaemonClient.Event.reply("a2", .done(tunnelId: nil, hostId: nil))
        let second = await events(client, until: reply)
        XCTAssertEqual(second, [reply])
        XCTAssertEqual(
            heard.value,
            [
                [
                    "type": "hello", "protocol": 1, "build": 77, "client": "menu_bar",
                    "can_take_over": true,
                ],
                [
                    "type": "action", "id": "a1",
                    "action": [
                        "type": "report_environment", "path": "/bin", "ssh_auth_sock": "/agent",
                    ],
                ],
                ["type": "action", "id": "a2", "action": ["type": "connect", "host_id": "h1"]],
            ])
    }

    func testStartsTheDaemonWhenNoneRuns() async throws {
        let path = path
        let daemon = Box<FakeDaemon?>(nil)
        let starts = Box(0)
        let client = client {
            starts.change { $0 += 1 }
            Thread.detachNewThread {
                Thread.sleep(forTimeInterval: 0.2)
                let fake = try? FakeDaemon(path) { peer, _ in
                    _ = peer.read()
                    peer.send(Self.welcome)
                    peer.waitForEnd()
                }
                daemon.change { $0 = fake }
            }
            return StartedDaemon()
        }
        let seen = await events(client, until: Self.accepted)
        XCTAssertEqual(seen, [.link(.starting), Self.accepted])
        XCTAssertEqual(starts.value, 1)
        daemon.value?.stop()
    }

    func testSaysWhyTheDaemonDidNotStart() async {
        let ended = client {
            let daemon = StartedDaemon()
            daemon.end = .init(succeeded: false, errors: "fwd: others can read it")
            return daemon
        }
        var seen = await events(ended)
        XCTAssertEqual(seen.last, .link(.failed(.didNotStart("fwd: others can read it"))))

        let missing = client { throw StartError(program: "/no/fwd", code: ENOENT) }
        seen = await events(missing)
        XCTAssertEqual(seen, [.link(.starting), .link(.failed(.cannotStart(code: ENOENT)))])

        let silent = client(.init(start: 0.3, pause: 0.01)) { StartedDaemon() }
        seen = await events(silent)
        XCTAssertEqual(seen.last, .link(.failed(.noAnswer)))
    }

    /// Another client starts the newer daemon; this one only waits for it.
    func testAfterAHandoverItWaitsAndStartsNothing() async throws {
        let first = try FakeDaemon(path) { peer, _ in
            _ = peer.read()
            peer.send(Self.welcome)
            peer.send(Self.state)
            _ = peer.read()
            peer.send(Self.closing("handover"))
        }
        let client = client()
        let link = DaemonClient.Event.link(.reconnecting(.handover))
        let seen = await events(client, until: link)
        XCTAssertEqual(
            seen, [.link(.starting), Self.accepted, try Self.emptyState, link])
        first.stop()
        try await Task.sleep(nanoseconds: 200_000_000)
        let second = try FakeDaemon(path) { peer, _ in
            _ = peer.read()
            peer.send(Self.welcome)
            peer.waitForEnd()
        }
        defer { second.stop() }
        let after = await events(client, until: Self.accepted)
        XCTAssertEqual(after, [Self.accepted])
    }

    func testAHandoverWithNobodyToTakeOverEndsInAMessage() async throws {
        let daemon = Box<FakeDaemon?>(nil)
        let fake = try FakeDaemon(path) { peer, _ in
            _ = peer.read()
            peer.send(Self.welcome)
            daemon.value?.stop()
            peer.send(Self.closing("handover"))
        }
        daemon.change { $0 = fake }
        let seen = await events(client(.init(start: 0.4, pause: 0.01)))
        XCTAssertEqual(
            seen,
            [
                .link(.starting), Self.accepted, .link(.reconnecting(.handover)),
                .link(.failed(.noAnswer)),
            ])
    }

    /// The older daemon waits for a login first, longer than a welcome may take.
    func testTakesOverFromAnOlderDaemon() async throws {
        let path = path
        let daemon = Box<FakeDaemon?>(nil)
        let old = try FakeDaemon(path) { peer, _ in
            _ = peer.read()
            peer.send(
                Self.handingOver.replacingOccurrences(of: "handing_over", with: "handover_waiting"))
            Thread.sleep(forTimeInterval: 0.6)
            daemon.value?.stop()
            peer.send(Self.handingOver)
        }
        daemon.change { $0 = old }
        let starts = Box(0)
        let client = client(.init(start: 3, welcome: 0.3, pause: 0.01)) {
            starts.change { $0 += 1 }
            let new = try FakeDaemon(path) { peer, _ in
                _ = peer.read()
                peer.send(Self.welcome)
                peer.waitForEnd()
            }
            daemon.change { $0 = new }
            return StartedDaemon()
        }
        let seen = await events(client, until: Self.accepted)
        XCTAssertEqual(seen, [.link(.starting), .link(.waitingToTakeOver), Self.accepted])
        XCTAssertEqual(starts.value, 1)
        daemon.value?.stop()
    }

    /// The program inside the app is older than the app says. It must not go on for ever.
    func testTakesOverOnlyOnce() async throws {
        let path = path
        let daemon = Box<FakeDaemon?>(nil)
        @Sendable func older() throws -> FakeDaemon {
            try FakeDaemon(path) { peer, _ in
                _ = peer.read()
                daemon.value?.stop()
                peer.send(Self.handingOver)
            }
        }
        let first = try older()
        daemon.change { $0 = first }
        let starts = Box(0)
        let client = client {
            starts.change { $0 += 1 }
            let next = try older()
            daemon.change { $0 = next }
            return StartedDaemon()
        }
        let seen = await events(client)
        XCTAssertEqual(seen, [.link(.starting), .link(.updateNeeded(.daemonIsOlder))])
        XCTAssertEqual(starts.value, 1)
    }

    /// One connection, then nothing: trying again would only repeat it.
    func testStopsWhenTryingAgainCannotHelp() async throws {
        let update = try XCTUnwrap(
            Fixtures.steps("flow-update-needed").first { $0.from == "daemon" }?.message)
        let updateLine = String(
            decoding: try JSONSerialization.data(withJSONObject: update), as: UTF8.self)
        let broken = Self.state.replacingOccurrences(of: "auto_reconnect", with: "something")
        let cases: [(lines: [String], link: Link)] = [
            ([updateLine], .updateNeeded(.appIsOlder)),
            ([updateLine.replacingOccurrences(of: "2", with: "0")], .updateNeeded(.daemonIsOlder)),
            (["not json"], .updateNeeded(.unreadable)),
            ([Self.closing("bad_message")], .updateNeeded(.unreadable)),
            ([Self.welcome, Self.state, Self.closing("bad_message")], .updateNeeded(.unreadable)),
            ([Self.welcome, Self.closing("line_too_long")], .updateNeeded(.unreadable)),
            ([Self.welcome, Self.closing("state_too_long")], .failed(.stateTooLong)),
            ([Self.welcome, Self.state, broken], .updateNeeded(.unreadable)),
        ]
        for (index, (lines, link)) in cases.enumerated() {
            path = try shortFolder(self).appendingPathComponent("\(index)").path
            let daemon = try FakeDaemon(path) { peer, _ in
                _ = peer.read()
                lines.forEach(peer.send)
                peer.waitForEnd()
            }
            let seen = await events(client())
            XCTAssertEqual(seen.last, .link(link), "\(lines)")
            try await Task.sleep(nanoseconds: 100_000_000)
            XCTAssertEqual(daemon.connections, 1, "\(lines)")
            daemon.stop()
        }
    }

    func testReconnectsAfterALostConnection() async throws {
        let daemon = try FakeDaemon(path) { peer, number in
            _ = peer.read()
            peer.send(Self.welcome)
            // Both ways to end, and a last line that was cut off.
            if number == 1 { return peer.send(Self.state, end: "") }
            if number == 2 { return peer.send(Self.closing("stopping")) }
            peer.send(Self.state)
            peer.waitForEnd()
        }
        defer { daemon.stop() }
        let seen = await events(client(), until: try Self.emptyState)
        let lost = DaemonClient.Event.link(.reconnecting(.lost))
        XCTAssertEqual(
            seen,
            [
                .link(.starting), Self.accepted, lost, Self.accepted, lost, Self.accepted,
                try Self.emptyState,
            ])
    }

    func testGivesUpOnADaemonThatKeepsEnding() async throws {
        let daemon = try FakeDaemon(path) { peer, _ in
            _ = peer.read()
            peer.send(Self.welcome)
        }
        defer { daemon.stop() }
        let seen = await events(client(.init(short: 5, pause: 0.01)))
        XCTAssertEqual(seen.last, .link(.failed(.keepsEnding)))
        XCTAssertEqual(daemon.connections, 3)
    }

    func testADaemonThatSaysNothingIsNoAnswer() async throws {
        let left = expectation(description: "the client closed its connection")
        let daemon = try FakeDaemon(path) { peer, _ in
            peer.waitForEnd()
            left.fulfill()
        }
        defer { daemon.stop() }
        let client = client(.init(welcome: 0.2))
        let seen = await events(client)
        XCTAssertEqual(seen, [.link(.starting), .link(.failed(.noAnswer))])
        await fulfillment(of: [left], timeout: 2)
        withExtendedLifetime(client) {}
    }

    func testNothingComesAfterClose() async throws {
        let daemon = try FakeDaemon(path) { peer, _ in
            _ = peer.read()
            peer.send(Self.welcome)
            peer.waitForEnd()
        }
        defer { daemon.stop() }
        let client = client()
        _ = await events(client, until: Self.accepted)
        client.close()
        XCTAssertNil(client.send(.stopAll))
        let after = await events(client)
        XCTAssertEqual(after, [])
        XCTAssertEqual(daemon.connections, 1)
    }

    // MARK: the socket

    private func socket(_ script: @escaping @Sendable (Peer) -> Void) throws -> LineSocket {
        let daemon = try FakeDaemon(path) { peer, _ in script(peer) }
        addTeardownBlock { daemon.stop() }
        return try LineSocket(path: path)
    }

    /// "\r\n" is one character in Swift, and a character can arrive in two parts.
    func testSplitsLinesOnTheNewlineByte() throws {
        let socket = try socket { peer in
            peer.send("a\r\nb\n\n", end: "")
            for byte in "é😀\nlast".utf8 {
                peer.send(bytes: [byte])
                usleep(2000)
            }
        }
        var lines: [String] = []
        while let line = try socket.readLine() {
            lines.append(String(decoding: line, as: UTF8.self))
        }
        XCTAssertEqual(lines, ["a\r", "b", "", "é😀"])
    }

    func testReadsALongLineAndStopsAtTheLimit() throws {
        let long = Wire.maxLine - 1
        let socket = try socket { peer in
            peer.send(bytes: [UInt8](repeating: 65, count: long) + [10])
            peer.send(bytes: [UInt8](repeating: 65, count: long + 2))
            peer.waitForEnd()
        }
        XCTAssertEqual(try socket.readLine()?.count, long)
        XCTAssertThrowsError(try socket.readLine()) {
            XCTAssertEqual($0 as? SocketError, .lineTooLong)
        }
    }

    /// The default is that the signal SIGPIPE ends the whole app.
    func testWritingToAClosedSocketFailsAndEndsNothing() throws {
        let socket = try socket { _ in }
        XCTAssertNil(try socket.readLine())
        var worked = true
        for _ in 0..<5 where worked { worked = socket.write(Data("x\n".utf8)) }
        XCTAssertFalse(worked)
    }

    /// This happens on every try while no daemon is there.
    func testAFailedConnectClosesItsFileOnce() {
        let results = Box<[Int32]>([])
        let closing: @Sendable (Int32) -> Int32 = { file in
            let result = close(file)
            results.change { $0.append(result) }
            return result
        }
        for path in [path, "/" + String(repeating: "a", count: 200)] {
            results.change { $0 = [] }
            XCTAssertThrowsError(try LineSocket(path: path, closeFile: closing))
            XCTAssertEqual(results.value, [0])
        }
    }

    func testTellsNoDaemonFromOtherTrouble() throws {
        XCTAssertThrowsError(try LineSocket(path: path)) {
            XCTAssertEqual($0 as? SocketError, .noDaemon)
        }
        // A socket file that an ended daemon left behind.
        try FakeDaemon(path) { _, _ in }.stop(leavingFile: true)
        XCTAssertThrowsError(try LineSocket(path: path)) {
            XCTAssertEqual($0 as? SocketError, .noDaemon)
        }
        XCTAssertThrowsError(try LineSocket(path: "/" + String(repeating: "a", count: 200))) {
            XCTAssertEqual($0 as? SocketError, .failed(ENAMETOOLONG))
        }
    }
}

/// A value that several threads change.
final class Box<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Value

    init(_ value: Value) { stored = value }

    var value: Value { lock.withLock { stored } }
    func change(_ body: (inout Value) -> Void) { lock.withLock { body(&stored) } }
}

/// The daemon's side of one connection.
final class Peer: @unchecked Sendable {
    private let file: Int32

    init(_ file: Int32) { self.file = file }

    func send(_ line: String) { send(line, end: "\n") }
    func send(_ line: String, end: String) { send(bytes: Array((line + end).utf8)) }

    func send(bytes: [UInt8]) {
        var rest = bytes[...]
        while !rest.isEmpty {
            let sent = rest.withUnsafeBytes { bytes in
                #if canImport(Darwin)
                    Darwin.send(file, bytes.baseAddress, bytes.count, 0)
                #else
                    Glibc.send(file, bytes.baseAddress, bytes.count, Int32(MSG_NOSIGNAL))
                #endif
            }
            guard sent > 0 else { return }
            rest = rest.dropFirst(sent)
        }
    }

    /// The next line, or an empty object at the end.
    func read() -> NSDictionary {
        var line: [UInt8] = []
        var byte: UInt8 = 0
        while recv(file, &byte, 1, 0) == 1, byte != 10 { line.append(byte) }
        return (try? JSONSerialization.jsonObject(with: Data(line))) as? NSDictionary ?? [:]
    }

    func waitForEnd() {
        var bytes = [UInt8](repeating: 0, count: 1024)
        while recv(file, &bytes, bytes.count, 0) > 0 {}
    }
}

/// Listens on a socket and runs a script for each connection, which ends with the script.
final class FakeDaemon: @unchecked Sendable {
    private let file: Int32
    private let path: String
    private let accepted = Box(0)
    private let stopped = Box(false)

    var connections: Int { accepted.value }

    init(_ path: String, _ script: @escaping @Sendable (Peer, Int) -> Void) throws {
        self.path = path
        #if canImport(Darwin)
            let stream = SOCK_STREAM
        #else
            let stream = Int32(SOCK_STREAM.rawValue)
        #endif
        let file = socket(AF_UNIX, stream, 0)
        self.file = file
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path.utf8) }
        unlink(path)
        let size = socklen_t(MemoryLayout<sockaddr_un>.size)
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(file, $0, size) }
        }
        guard bound == 0, listen(file, 8) == 0 else { throw SocketError.failed(errno) }
        let (accepted, stopped) = (accepted, stopped)
        Thread.detachNewThread {
            while true {
                let connection = accept(file, nil, nil)
                guard connection >= 0, !stopped.value else {
                    if connection >= 0 { close(connection) }
                    close(file)
                    return
                }
                accepted.change { $0 += 1 }
                let number = accepted.value
                Thread.detachNewThread {
                    #if canImport(Darwin)
                        var on: Int32 = 1
                        setsockopt(
                            connection, SOL_SOCKET, SO_NOSIGPIPE, &on,
                            socklen_t(MemoryLayout<Int32>.size))
                    #endif
                    script(Peer(connection), number)
                    close(connection)
                }
            }
        }
    }

    /// Nobody can connect afterwards. Open connections go on.
    func stop(leavingFile: Bool = false) {
        guard !stopped.value else { return }
        stopped.change { $0 = true }
        // Wakes the thread, which closes the socket.
        _ = try? LineSocket(path: path)
        if !leavingFile { unlink(path) }
        for _ in 0..<200 where fcntl(file, F_GETFD) != -1 { usleep(1000) }
    }
}
