import XCTest

@testable import ForwardPortCore

/// What the user must read before a port opens to anyone, and about a port that stays closed.
final class ConnectOpensTests: XCTestCase {
    /// "h1" in this state, with so many stopped tunnels that were agreed to for anyone.
    private func stopped(_ connection: Connection, ports: [UInt16] = [8025]) throws -> DaemonState {
        var state = try Fixtures.state("state-main")
        state.hosts[0].connection = connection
        let shape = try XCTUnwrap(state.tunnels.first { $0.id == "t6" })
        state.tunnels = ports.map { port in
            var tunnel = shape
            (tunnel.id, tunnel.hostId) = (TunnelId(rawValue: "s\(port)"), "h1")
            tunnel.direction = .expose(askedFor: .anyone, whoCanConnect: .nobody)
            (tunnel.status, tunnel.serverPort, tunnel.localPort) = (.stopped, port, port)
            return tunnel
        }
        return state
    }

    private func model(_ state: DaemonState) -> PopoverModel {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        return model
    }

    private func message(_ state: DaemonState) throws -> Message {
        let page = try XCTUnwrap(HostDetail("h1", in: state, clientId: "c1"))
        guard case .message(let message) = page.body else {
            XCTFail("no message")
            throw CancellationError()
        }
        return message
    }

    func testEveryConnectButtonSaysWhatItOpens() throws {
        let name = try Fixtures.state("state-main").hosts[0].name
        let leads = " It leads to mailpit on port 8025 on this Mac."
        let both =
            "opens 2 ports on \(name) to anyone. Behind them on this Mac: mailpit on port 8025, "
            + "mailpit on port 9000."
        for (connection, button, connecting) in [
            (Connection.notConnected, "Connect", "Connecting"),
            (.needsLogin, "Log In…", "Logging in"),
            (.dropped, "Reconnect", "Reconnecting"),
            (.failed(.unreachable, sshText: []), "Try Again", "Trying again"),
        ] {
            let message = try message(try stopped(connection))
            XCTAssertEqual(message.choices.last?.title, button)
            XCTAssertTrue(
                message.text.plain.hasSuffix(
                    " \(connecting) opens port 8025 on \(name) to anyone." + leads),
                message.text)
        }
        let two = try message(try stopped(.notConnected, ports: [8025, 9000]))
        XCTAssertTrue(two.text.plain.hasSuffix(both), two.text)
        XCTAssertFalse(
            try message(try stopped(.notConnected, ports: [])).text.contains("anyone"))
    }

    func testTryAgainInAWindowSaysItToo() throws {
        let changed = try Fixtures.state("state-host-key-changed").hosts
        let host = try XCTUnwrap(
            changed.first { if case .hostKeyChanged = $0.connection { true } else { false } })
        var state = try stopped(host.connection)
        state.hosts[0].id = "h1"
        let opens =
            "Trying again opens port 8025 on \(state.hosts[0].name) to anyone. It leads to mailpit on port "
            + "8025 on this Mac."
        var model = model(state)
        _ = model.perform(.showKeyChange("h1"))
        XCTAssertEqual(model.keyChangeWindow?.opens?.plain, opens)
        model.sent(.connect("h1"), id: "a1")
        XCTAssertNil(model.keyChangeWindow?.opens)

        guard case .prompt(var prompt) = try Wire.read(try Fixtures.data("prompt-code")) else {
            return XCTFail("no prompt")
        }
        (prompt.hostId, prompt.actionId) = ("h1", "a1")
        state.hosts[0].connection = .failed(.loginRefused, sshText: [])
        model = self.model(try stopped(.connecting))
        model.sent(.connect("h1"), id: "a1")
        _ = model.handle(.prompt(prompt))
        _ = model.handle(.state(state))
        _ = model.handle(
            .reply("a1", .failed(.notConnected(.loginRefused), sshText: [])))
        let window = try XCTUnwrap(model.loginWindow(1))
        XCTAssertEqual(window.choices.first?.title, "Try Again")
        XCTAssertEqual(window.text.plain.hasSuffix(opens), true)
    }

    func testOpeningThePageDoesNotConnectSuchAHost() throws {
        var model = model(try stopped(.notConnected))
        XCTAssertFalse(model.perform(.showHost("h1")).contains(.send(.connect("h1"))))
        model = self.model(try stopped(.notConnected, ports: []))
        XCTAssertTrue(model.perform(.showHost("h1")).contains(.send(.connect("h1"))))
    }

    func testAPortThatWaitsForAScan() throws {
        var state = try stopped(.connected(responseMs: 1))
        state.tunnels[0].status = .reconnecting
        state.tunnels[0].localPort = 4000
        state.tunnels[0].needsLook = true
        var key = ReturnKey(isTaken: false)
        let text =
            "Forward Port cannot see which program has port 4000 on this Mac. The port is closed "
            + "until it can."
        XCTAssertEqual(TunnelRow(state.tunnels[0], in: state, returnKey: &key).notice?.plain, text)
        XCTAssertTrue(state.tunnels[0].isProblem)
        state.tunnels[0].needsLook = false
        XCTAssertNil(TunnelRow(state.tunnels[0], in: state, returnKey: &key).notice)
    }

    func testTheDaemonsOwnSentenceIsNotAQuoteOfSsh() throws {
        let sent = [
            "This machine could not be scanned, so Forward Port cannot tell which program has "
                + "port 4000. Nothing was opened."
        ]
        let shown =
            "This Mac could not be scanned, so Forward Port cannot tell which program has port "
            + "4000. Nothing was opened."
        var state = try stopped(.connected(responseMs: 1))
        let expose = DaemonAction.expose("h1", localPort: 4000, serverPort: 4000, openTo: .anyone)
        let notice = try XCTUnwrap(
            Notice(.refused(.other, tunnelId: nil), sshText: sent, to: expose, in: state))
        XCTAssertEqual(notice.text, shown)
        XCTAssertEqual(notice.sshText, [])

        state.tunnels[0].status = .refused(.other, sshText: sent)
        var key = ReturnKey(isTaken: false)
        let row = TunnelRow(state.tunnels[0], in: state, returnKey: &key)
        XCTAssertEqual(row.notice?.hasPrefix(shown), true)
        XCTAssertEqual(row.sshText, [])
    }

    /// Stop, Disconnect and Stop All cancel what a handover held back.
    func testAStartThatTheUserStoppedSaysNothing() throws {
        let state = try stopped(.connected(responseMs: 1))
        for action in [
            DaemonAction.start("s8025"),
            .expose("h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly),
        ] {
            var model = model(state)
            model.sent(action, id: "a1")
            _ = model.handle(
                .reply("a1", .failed(.loginCancelled(timedOut: false), sshText: [])))
            XCTAssertNil(model.notice)
            XCTAssertNil(model.page.form)
        }
    }
}
