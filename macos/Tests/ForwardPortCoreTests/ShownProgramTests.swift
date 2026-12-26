import XCTest

@testable import ForwardPortCore

/// A yes to "anyone" counts for the program that was on the screen, and for no other.
final class ShownProgramTests: XCTestCase {
    private let python = ShownProgram(name: "python3")

    /// The page of "h1" on the side of this Mac.
    private func onThisMac(_ state: DaemonState) -> PopoverModel {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        _ = model.perform(.showHost("h1"))
        model.page.side = .thisMac
        return model
    }

    private func running(_ port: UInt16, _ program: String?, in state: DaemonState) -> DaemonState {
        var state = state
        guard case .done(let at, var ports, let left, let mayMiss) = state.localScan else {
            return state
        }
        for index in ports.indices where ports[index].port == port {
            ports[index].program = program
        }
        state.localScan = .done(
            scannedAt: at, ports: ports, portsLeftOut: left, mayMissPorts: mayMiss)
        return state
    }

    private func row(_ port: String, _ model: PopoverModel) throws -> HostDetail.PortRow {
        guard case .ports(let ports) = model.hostDetail?.body else {
            XCTFail("no ports")
            throw CancellationError()
        }
        return try XCTUnwrap(ports.rows.first { $0.port == port })
    }

    private func askToOpen(_ model: inout PopoverModel) throws {
        let entry = try row("4000", model).menu.compactMap(\.command)[1]
        _ = model.perform(entry)
    }

    func testTheQuestionClosesWhenAnotherProgramTakesThePort() throws {
        let state = try Fixtures.state("state-main")
        var model = onThisMac(state)
        try askToOpen(&model)
        _ = model.handle(.state(state))
        XCTAssertNotNil(model.page.form)
        _ = model.handle(.state(running(4000, "ruby", in: state)))
        XCTAssertNil(model.page.form)
        XCTAssertEqual(
            model.notice?.text,
            "The program on port 4000 of this Mac is not the same any more, so the question was "
                + "closed. Nothing was opened.")
        XCTAssertEqual(model.confirmForm(), [])
    }

    func testTheReplyForAnotherProgramOpensNoQuestion() throws {
        let state = try Fixtures.state("state-expose-closed")
        for (action, tunnel) in [
            (
                DaemonAction.expose(
                    "h1", localPort: 4000, serverPort: 4000, openTo: .anyone, program: python),
                TunnelId?.none
            ),
            (.allowAnyone("t3", program: python), "t3"),
        ] {
            var model = onThisMac(state)
            model.sent(action, id: "a1")
            _ = model.handle(
                .reply("a1", .failed(.closed(.programChanged, tunnelId: tunnel), sshText: [])))
            let port = tunnel == nil ? 4000 : try XCTUnwrap(state.tunnels.first).localPort
            XCTAssertNil(model.page.form)
            XCTAssertEqual(
                model.notice?.text,
                "The program on port \(port) of this Mac is not the same any more. Nothing was "
                    + "opened.")
        }
    }

    /// Only a port on which nothing listens is opened for whatever comes.
    func testSaysWhatWasShownAfterTheDaemonAsks() throws {
        let state = try Fixtures.state("state-main")
        var unseen = state
        unseen.localScan = .noTool
        for (state, port, program) in [
            (state, UInt16(4000), ShownProgram?.some(python)),
            (state, 4999, nil),
            (unseen, 4000, ShownProgram()),
        ] {
            var model = onThisMac(state)
            let asked = DaemonAction.expose(
                "h1", localPort: port, serverPort: port, openTo: .serverOnly)
            model.sent(asked, id: "a1")
            _ = model.handle(
                .reply("a1", .failed(.closed(.wouldOpenToAnyone, tunnelId: nil), sshText: [])))
            let form = try XCTUnwrap(model.page.form, "port \(port)")
            XCTAssertEqual(
                form.action(),
                .expose(
                    "h1", localPort: port, serverPort: port, openTo: .anyone, program: program))
        }
    }

    func testAClosedTunnelNamesTheProgramThatItsButtonSends() throws {
        var state = try Fixtures.state("state-expose-closed")
        state.tunnels[0].program = nil
        state.tunnels[0].programBefore = nil
        state.tunnels[0].localPort = 4000
        state.localScan = try Fixtures.state("state-main").localScan
        var key = ReturnKey(isTaken: false)
        let row = TunnelRow(state.tunnels[0], in: state, returnKey: &key)
        XCTAssertEqual(row.thisMac.line, .plain("python3"))
        XCTAssertEqual(
            row.noticeChoices.first?.command,
            .send(.allowAnyone(state.tunnels[0].id, program: python)))
    }

    func testSaysThatStartingOpensToAnyone() throws {
        let state = try Fixtures.state("state-main")
        var tunnel = try XCTUnwrap(state.tunnels.first { $0.id == "t6" })
        tunnel.direction = .expose(askedFor: .anyone, whoCanConnect: .nobody)
        for (status, start) in [
            (TunnelStatus.notRunning, "Starting it"), (.stopped, "Starting it"),
            (.refused(.serverSaidNo, sshText: []), "Trying again"),
        ] {
            tunnel.status = status
            var key = ReturnKey(isTaken: false)
            let row = TunnelRow(tunnel, in: state, returnKey: &key)
            let notice = try XCTUnwrap(row.notice)
            XCTAssertTrue(
                notice.plain.hasSuffix(
                    "\(start) opens port 8025 on cedar-build to anyone. It leads to mailpit on port "
                        + "8025 on this Mac."), notice)
        }
    }

    func testAHostThatTheConfigNamesTooSaysSo() throws {
        let state = try Fixtures.state("state-host-added-same-name")
        let text = "Your SSH config also has a host spruce-api. This one is used here."
        XCTAssertEqual(HostDetail("h12", in: state, clientId: "c1")?.sameName?.plain, text)
        XCTAssertNil(HostDetail("h1", in: state, clientId: "c1")?.sameName)
    }
}
