import XCTest

@testable import ForwardPortCore

/// Every question that opens a port to anyone names the program that it leads to, and a name of
/// a server or the config keeps its own direction.
final class NamedProgramTests: XCTestCase {
    private let leads = " It leads to python3 on port 4000 on this Mac."

    private func model(_ state: DaemonState) -> PopoverModel {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        _ = model.perform(.showHost("h1"))
        model.page.side = .thisMac
        return model
    }

    func testTheQuestionFromARowNamesIt() throws {
        var model = model(try Fixtures.state("state-main"))
        guard case .ports(let ports) = model.hostDetail?.body else { return XCTFail("no ports") }
        let row = try XCTUnwrap(ports.rows.first { $0.port == "4000" })
        _ = model.perform(row.menu.compactMap(\.command)[1])
        XCTAssertEqual(
            model.page.form?.text.plain,
            "Anyone who can reach atlas-staging will be able to connect to python3 on port 4000 "
                + "on this Mac.")
    }

    func testTheQuestionAfterTheCheckNamesIt() throws {
        let state = try Fixtures.state("state-main")
        for reason in [
            ClosedReason.wouldOpenToAnyone, .cannotTell(.noScan), .cannotTell(.unclearScan),
            .openedToAnyone,
        ] {
            var model = model(state)
            model.sent(
                .expose("h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly), id: "a1")
            _ = model.handle(.reply("a1", .failed(.closed(reason, tunnelId: nil), sshText: [])))
            let text = try XCTUnwrap(model.page.form?.text.plain)
            XCTAssertTrue(text.contains(leads), text)
        }
    }

    func testAClosedTunnelNamesIt() throws {
        var state = try Fixtures.state("state-expose-closed")
        state.localScan = try Fixtures.state("state-main").localScan
        state.tunnels[0].localPort = 4000
        state.tunnels[0].programBefore = nil
        for program in ["python3", nil] {
            state.tunnels[0].program = program
            for reason in [
                ClosedReason.wouldOpenToAnyone, .cannotTell(.noScan), .openedToAnyone,
                .programChanged,
            ] {
                state.tunnels[0].status = .closed(reason)
                var key = ReturnKey(isTaken: false)
                let notice = try XCTUnwrap(
                    TunnelRow(state.tunnels[0], in: state, returnKey: &key).notice?.plain)
                // With its own name, that sentence has said it already.
                let saidItAlready = reason == .programChanged && program != nil
                XCTAssertEqual(notice.hasSuffix(leads), !saidItAlready, notice)
                XCTAssertTrue(notice.contains("python3"), notice)
            }
        }
    }

    func testANameKeepsItsOwnDirection() throws {
        var state = try Fixtures.state("state-main")
        let name = "\u{05E9}\u{05E8}\u{05EA}"
        state.hosts[0].name = name
        state.hosts[0].connection = .notConnected
        let page = try XCTUnwrap(HostDetail(state.hosts[0].id, in: state, clientId: "c1"))
        guard case .message(let message) = page.body else { return XCTFail("no message") }
        XCTAssertEqual(
            message.text, "Connect to see which ports are listening on \u{2068}\(name)\u{2069}.")
        // Alone it needs nothing.
        XCTAssertEqual(page.name, name)
    }
}
