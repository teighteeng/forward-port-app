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
        XCTAssertNotEqual(try notice(.anyone, "node"), unseen)
        XCTAssertNil(try notice(.serverOnly, nil)?.range(of: "cannot see"))
    }
}
