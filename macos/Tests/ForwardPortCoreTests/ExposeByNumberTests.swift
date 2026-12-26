import XCTest

@testable import ForwardPortCore

/// Exposing a port of a Mac that cannot be scanned.
final class ExposeByNumberTests: XCTestCase {
    private func state(_ scan: Scan = .noTool) throws -> DaemonState {
        var state = try Fixtures.state("state-main")
        state.localScan = scan
        return state
    }

    private func onThisMac(_ scan: Scan = .noTool) throws -> PopoverModel {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try state(scan)))
        _ = model.perform(.showHost("h1"))
        model.page.side = .thisMac
        return model
    }

    private func form(_ model: PopoverModel) throws -> ByNumber {
        guard case .byNumber(let form) = model.hostDetail?.body else {
            throw CocoaError(.featureUnsupported)
        }
        return form
    }

    func testAsksForThePortAndExposesItForTheServerOnly() throws {
        var model = try onThisMac()
        XCTAssertEqual(try form(model).confirm, "Expose")
        XCTAssertEqual(try form(model).others, [])
        // Typed for a forward: not for this side.
        model.page.serverPort = "22"
        model.page.localPort = "22"
        XCTAssertEqual(model.forwardByNumber(), [])
        XCTAssertEqual(model.page.numberProblem, PortForm.wrongPort)
        model.page.exposeLocalPort = "4000"
        XCTAssertNil(model.page.numberProblem)
        XCTAssertTrue(try form(model).forwardIsDefault)
        model.page.exposeServerPort = "4001"
        let action = DaemonAction.expose(
            "h1", localPort: 4000, serverPort: 4001, openTo: .serverOnly)
        XCTAssertEqual(model.forwardByNumber(), [.send(action)])
        XCTAssertEqual(model.page.exposeLocalPort, "")
        XCTAssertEqual(model.page.serverPort, "22")
    }

    func testAFailedScanSaysWhatSshSaidAndCanBeTriedAgain() throws {
        let model = try onThisMac(.failed(sshText: ["no"]))
        XCTAssertEqual(try form(model).sshText, ["no"])
        XCTAssertEqual(try form(model).others.map(\.command), [.send(.scan(nil))])
    }

    func testAsksTheSameQuestionsAfterIt() throws {
        for (error, confirm) in [
            (ActionError.closed(.wouldOpenToAnyone, tunnelId: nil), "Open to Anyone"),
            (.closed(.cannotTell(.noScan), tunnelId: nil), "Open Anyway"),
            (.refused(.serverPortTaken(usedBy: .program(nil)), tunnelId: nil), "Expose"),
        ] {
            var model = try onThisMac()
            let action = DaemonAction.expose(
                "h1", localPort: 4000, serverPort: 4001, openTo: .serverOnly)
            model.sent(action, id: "a1")
            _ = model.handle(.reply("a1", .failed(error, sshText: [])))
            XCTAssertEqual(model.hostDetail?.form?.confirm, confirm)
        }
    }

    func testAnEmptyServerPortIsTheSameNumber() throws {
        var model = try onThisMac()
        model.page.exposeLocalPort = "4000"
        XCTAssertEqual(
            model.forwardByNumber(),
            [.send(.expose("h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly))])
    }

    func testReadsThatAScanMayMissPorts() throws {
        let state = try Fixtures.state("state-scan-may-miss-ports")
        guard case .done(_, _, _, true) = state.host("h1")?.scan else { return XCTFail() }
        guard case .done(_, _, _, false) = state.localScan else { return XCTFail() }
    }

    func testAnEmptyListThatMayMissPortsAsksForTheNumber() throws {
        let empty = Scan.done(scannedAt: 1, ports: [], portsLeftOut: 0, mayMissPorts: true)
        var state = try state(empty)
        state = state.changing("h1") { (host: inout RemoteHost) in host.scan = empty }
        for (side, title, expose) in [
            (
                HostDetail.Side.server, "The scan of atlas-staging may not see every port.", false
            ), (.thisMac, "The scan of this Mac may not see every port.", true),
        ] {
            var input = HostDetail.Input()
            input.side = side
            let page = try XCTUnwrap(HostDetail("h1", in: state, clientId: "c1", input: input))
            guard case .byNumber(let form) = page.body else { return XCTFail("no fields") }
            XCTAssertEqual(form.title.plain, title)
            XCTAssertEqual(form.isExpose, expose)
            XCTAssertEqual(form.others, [])
            XCTAssertFalse(page.tabs.contains { $0.title.contains("(0)") })
        }
    }

    func testAListThatMayMissPortsLeadsToTheFieldsAndBack() throws {
        var state = try Fixtures.state("state-scan-may-miss-ports")
        guard case .done(let at, let ports, _, _) = state.host("h1")?.scan else { return XCTFail() }
        state.localScan = .done(scannedAt: at, ports: ports, portsLeftOut: 0, mayMissPorts: true)
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        _ = model.perform(.showHost("h1"))
        for side in [HostDetail.Side.server, .thisMac] {
            model.page.side = side
            let what = side == .server ? "atlas-staging" : "this Mac"
            let note = "The scan of \(what) may not see every port."
            XCTAssertEqual(model.hostDetail?.notes.map(\.plain).contains(note), true)
            let type = try XCTUnwrap(model.hostDetail?.typePort)
            _ = model.perform(type.command)
            XCTAssertEqual(try form(model).title.plain, note)
            _ = model.perform(try XCTUnwrap(try form(model).others.first).command)
            XCTAssertNotNil(model.hostDetail?.typePort)
        }
        // Sent: back to the list.
        _ = model.perform(.showPortFields(true))
        model.page.exposeLocalPort = "4000"
        XCTAssertEqual(model.forwardByNumber().count, 1)
        XCTAssertNotNil(model.hostDetail?.typePort)
    }

    func testSaysThatItCannotCheckTheProgramRightNow() throws {
        let state = try state().changing("t3") { (tunnel: inout Tunnel) in
            tunnel.direction = .expose(askedFor: .anyone, whoCanConnect: .anyone)
            tunnel.answering = .notChecked
        }
        var key = ReturnKey(isTaken: true)
        let tunnel = try XCTUnwrap(state.tunnels.first { $0.id == "t3" })
        XCTAssertEqual(
            TunnelRow(tunnel, in: state, returnKey: &key).notice,
            "Forward Port cannot check right now which program uses port 3000, so it would not "
                + "notice another one.")
    }

    func testSaysThatItCannotSeeTheProgramOfAnOpenPort() throws {
        let unseen =
            "Forward Port cannot see which program uses port 3000, so it would not notice another "
            + "one."
        func notice(_ who: WhoCanConnect, _ program: String?) throws -> String? {
            let state = try state().changing("t3") { (tunnel: inout Tunnel) in
                tunnel.direction = .expose(askedFor: .anyone, whoCanConnect: who)
                tunnel.program = program
                tunnel.answering = .notChecked
            }
            var key = ReturnKey(isTaken: true)
            let tunnel = try XCTUnwrap(state.tunnels.first { $0.id == "t3" })
            return TunnelRow(tunnel, in: state, returnKey: &key).notice
        }
        XCTAssertEqual(try notice(.anyone, nil), unseen)
        XCTAssertEqual(try notice(.notConfirmed, nil)?.hasSuffix(" " + unseen), true)
        XCTAssertEqual(
            try notice(.anyone, "node")?.contains("cannot check right now"), true)
        XCTAssertNil(try notice(.serverOnly, nil)?.range(of: "cannot see"))
    }
}
