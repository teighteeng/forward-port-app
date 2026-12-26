import Foundation
import XCTest

@testable import ForwardPortCore

final class MessageTests: XCTestCase {
    /// Every message to a client in every fixture, whichever client it goes to.
    func testReadsEveryFixture() throws {
        let names = try Fixtures.names()
        XCTAssertGreaterThan(names.count, 60)
        var types: [String: Int] = [:]
        for name in names {
            guard !name.hasPrefix("flow-"), !name.hasPrefix("list-") else {
                for step in try Fixtures.steps(name)
                where step.from == "daemon" && step.to != "askpass" {
                    XCTAssertNoThrow(try step.daemonMessage(), "\(name): \(step.message)")
                    types[step.message["type"] as? String ?? "?", default: 0] += 1
                }
                continue
            }
            XCTAssertNoThrow(try Wire.read(try Fixtures.data(name)), name)
            types[String(name.prefix { $0 != "-" }), default: 0] += 1
        }
        XCTAssertEqual(Set(types.keys), ["welcome", "state", "reply", "prompt", "closing"])
    }

    /// Everything a client says in the fixtures, built in Swift. The menu bar app and the
    /// terminal send the same form.
    private static let spoken: [ClientMessage] = {
        let environment = DaemonAction.reportEnvironment(
            path: "/usr/local/bin:/usr/bin:/bin", sshAuthSock: "/tmp/made-up-agent.sock")
        let list: [DaemonAction] = [
            .showHost("h1"), .showHost(nil), .connect("h1"), .disconnect("h1"), .scan("h1"),
            .scan(nil), .forward("h1", serverPort: 3100, localPort: 3100),
            .expose("h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly),
            .expose(
                "h1", localPort: 4000, serverPort: 4000, openTo: .anyone,
                program: ShownProgram(name: "python3")),
            .expose(
                "h1", localPort: 4000, serverPort: 4000, openTo: .anyone, program: ShownProgram()),
            .start("t5"), .stop("t2"), .allowAnyone("t3"),
            .allowAnyone("t3", program: ShownProgram(name: "node")),
            .changePort("t3", port: 3001),
            .changeTunnel("t2", saved: true),
            .changeTunnel("t1", autoReconnect: false, startAtLogin: false),
            .addHost(
                NewHost(name: "spruce-api", address: "203.0.113.24", port: 22, user: "deploy")),
            .addHost(
                NewHost(
                    name: "maple-db", address: "maple-db", port: 22, user: "admin",
                    keyFile: "~/.ssh/id_ed25519", jumpHost: "edge-gate")),
            .removeHost("h12"), .hideHost("h10", hidden: false),
            .changeSettings(scanEverySeconds: 30), .changeSettings(autoReconnect: false),
            .stopAll, .checkConnections(.networkChanged), .checkConnections(.wokeUp), environment,
        ]
        return list.enumerated().map { .action(id: ActionId(rawValue: "a\($0 + 1)"), $1) } + [
            .hello(Hello(build: 1_798_100_000)),
            .hello(Hello(build: 1_798_100_000, client: .tui)),
            .hello(Hello(build: 1_798_190_000, client: .tui)),
            .action(id: "a0", environment),
            .action(id: "a1", .connect("h1")),
            .action(id: "a2", .connect("h1")),
            .action(
                id: "a1", .expose("h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly)),
            .action(
                id: "a2",
                .expose(
                    "h1", localPort: 4000, serverPort: 4000, openTo: .anyone,
                    program: ShownProgram(name: "python3"))),
            .answer(promptId: "p1", .text(Secret("not-a-real-password-1"))),
            .answer(promptId: "p2", .text(Secret("not-a-real-password-2"))),
            .answer(promptId: "p1", .cancel),
            .answer(promptId: "p2", .trustHostKey),
        ]
    }()

    func testWritesEveryMessageAsInTheFixtures() throws {
        // As text, because Foundation on Linux finds equal objects different.
        func sorted(_ json: Any) throws -> String {
            let data = try JSONSerialization.data(withJSONObject: json, options: .sortedKeys)
            return String(decoding: data, as: UTF8.self)
        }
        let spoken = try Self.spoken.map { message in
            let line = try Wire.line(message)
            XCTAssertEqual(line.filter { $0 == UInt8(ascii: "\n") }.count, 1)
            XCTAssertEqual(line.last, UInt8(ascii: "\n"))
            return try sorted(JSONSerialization.jsonObject(with: line))
        }
        var used = Set<Int>()
        for name in try Fixtures.conversations() {
            for step in try Fixtures.steps(name) where ["menu_bar", "tui"].contains(step.from) {
                let wanted = try sorted(step.message)
                let index = spoken.firstIndex(of: wanted)
                XCTAssertNotNil(index, "\(name): nothing in Swift writes \(wanted)")
                index.map { _ = used.insert($0) }
            }
        }
        XCTAssertEqual(
            Self.spoken.indices.filter { !used.contains($0) }.map { "\(Self.spoken[$0])" }, [],
            "not in any fixture")
    }

    /// No fixture has it: missing counts as no, so only yes is written.
    func testWritesThatTheListIsShown() throws {
        let line = try Wire.line(.action(id: "a1", .showHost(nil, showsList: true)))
        let message = try XCTUnwrap(
            JSONSerialization.jsonObject(with: line) as? [String: Any])
        let action = try XCTUnwrap(message["action"] as? [String: Any])
        XCTAssertEqual(action["shows_list"] as? Bool, true)
    }

    func testTheProtocolNumberIsTheOneOfTheFixtures() throws {
        var hellos = 0
        for name in try Fixtures.conversations() {
            for step in try Fixtures.steps(name) where step.message["type"] as? String == "hello" {
                XCTAssertEqual(step.message["protocol"] as? Int, Wire.protocolNumber, name)
                hellos += 1
            }
        }
        XCTAssertGreaterThan(hellos, 0)
    }

    func testReadsWhatItDoesNotKnowTheCarefulWay() throws {
        let state = try Fixtures.state("state-from-newer-daemon")
        XCTAssertEqual(state.tunnels[0].whoCanConnect, .anyone)

        func read(_ text: String) throws -> DaemonMessage { try Wire.read(Data(text.utf8)) }
        XCTAssertEqual(
            try read(
                #"{"type":"welcome","protocol":9,"build":1,"client_id":"c1","verdict":"later"}"#),
            .welcome(Welcome(protocol: 9, build: 1, clientId: "c1", verdict: .updateNeeded)))
        XCTAssertEqual(
            try read(
                #"{"type":"reply","id":"a1","outcome":{"type":"failed","error":"#
                    + #"{"type":"login_elsewhere","client_id":"c2","client":"browser"}}}"#),
            .reply(
                id: "a1", .failed(.loginElsewhere(clientId: "c2", client: .command), sshText: [])))
    }

    /// Without a fallback, or a required field missing: the app then says "Update needed".
    func testDoesNotGuessAnythingElse() {
        for text in [
            #"{"type":"news"}"#,
            #"{"type":"closing","reason":"tired"}"#,
            #"{"type":"state","hosts":[],"tunnels":[]}"#,
            #"{"no_type":1}"#, "[]", "", "\"state\"",
        ] {
            XCTAssertThrowsError(try Wire.read(Data(text.utf8)), text)
        }
    }

    func testTimesAndTextsOfAScan() throws {
        let state = try Fixtures.state("state-main")
        guard case .done(let at, let ports, let leftOut, false) = state.localScan else {
            return XCTFail("not scanned")
        }
        XCTAssertEqual(at, 1_798_199_992)
        XCTAssertEqual(ports.first?.program, "node")
        XCTAssertEqual(leftOut, 0)
        let failed = try Fixtures.state("state-scan-failed").host("h2")
        XCTAssertEqual(
            failed?.scan, .failed(sshText: ["bash: fork: Cannot allocate memory"]))
    }

    func testATypedAnswerPrintsAsHidden() throws {
        let typed = "not-a-real-password"
        let secret = Secret(typed)
        let message = ClientMessage.answer(promptId: "p1", .text(secret))
        var dumped = ""
        dump(message, to: &dumped)
        dump(secret, to: &dumped)
        let texts = [
            "\(secret)", String(describing: secret), String(reflecting: secret), "\(message)",
            String(reflecting: message), "\([message])", "\(Optional(secret) as Any)", dumped,
        ]
        for text in texts {
            XCTAssertTrue(text.contains("hidden"), text)
            XCTAssertFalse(text.contains(typed), text)
        }
        XCTAssertFalse((secret as Any) is any Encodable)
        // It does reach the daemon.
        XCTAssertTrue(String(decoding: try Wire.line(message), as: UTF8.self).contains(typed))
    }
}
