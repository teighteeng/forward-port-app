import XCTest

@testable import ForwardPortCore

/// The files of saved tunnels and settings that cannot be used, and saved tunnels that do not run.
final class SavedTunnelTests: XCTestCase {
    private static let fixture = "state-saved-and-settings-damaged"
    private static let newer =
        "Your settings are from a newer version of Forward Port, so Forward Port uses its default "
        + "settings. They are safe. Run macos/fwd-install-app to update this app."

    private func connected(_ state: DaemonState) -> PopoverModel {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        return model
    }

    /// What the user reads when the daemon answers `action` with `error`.
    private func notice(
        _ action: DaemonAction, _ error: ActionError, in state: DaemonState
    ) -> String? {
        Notice(error, sshText: [], to: action, in: state)?.text
    }

    func testSaysWhichFilesCannotBeUsed() throws {
        var state = try Fixtures.state(Self.fixture)
        let saved =
            "The file saved.json in the state folder of Forward Port could not be read, so the "
            + "tunnels saved in it are not listed. A copy of it is kept when you save one."
        let settings =
            "The file settings.json in the state folder of Forward Port could not be read, so "
            + "Forward Port uses its default settings. A copy of it is kept when you change one."
        XCTAssertEqual(HostList(state, clientId: "c1").banners.map(\.text), [saved, settings])

        // Damaged: the controls work, and writing makes the file good again.
        var model = connected(state)
        _ = model.openSettings()
        var daemon = try XCTUnwrap(model.settingsWindow?.daemon)
        XCTAssertEqual(daemon.fileWarning, settings)
        XCTAssertEqual([daemon.canChangeScan, daemon.reconnect.isEnabled], [true, true])

        state.settingsFileProblem = .needsNewerBuild
        _ = model.handle(.state(state))
        daemon = try XCTUnwrap(model.settingsWindow?.daemon)
        XCTAssertEqual(daemon.fileWarning, Self.newer)
        XCTAssertEqual([daemon.canChangeScan, daemon.reconnect.isEnabled], [false, false])

        // The daemon clears them after the first write.
        (state.savedFileProblem, state.settingsFileProblem) = (nil, nil)
        _ = model.handle(.state(state))
        XCTAssertNil(model.settingsWindow?.daemon?.fileWarning)
        XCTAssertEqual(HostList(state, clientId: "c1").banners, [])
    }

    func testCannotSaveBlamesTheFileThatTheActionWrites() throws {
        var state = try Fixtures.state("state-main")
        state.hostsFileProblem = .damaged
        state.settingsFileProblem = .needsNewerBuild
        state.warnings = [.savedTunnelsNeedNewerBuild]
        func why(_ action: DaemonAction) -> String? { notice(action, .cannotSave, in: state) }

        XCTAssertEqual(
            why(.hideHost("h1", hidden: true))?.contains("hosts.json"), true)
        XCTAssertEqual(
            why(.changeSettings(autoReconnect: false)), "Nothing was done. " + Self.newer)
        for action in [
            DaemonAction.changeTunnel("t1", saved: true), .changePort("t1", port: 1),
            .allowAnyone("t1"),
        ] {
            XCTAssertEqual(
                why(action),
                "Nothing was done. Your saved tunnels are from a newer version of Forward Port, "
                    + "so they are not listed. They are safe. Run macos/fwd-install-app to update "
                    + "this app.")
        }
        // A damaged settings file is written over, so then it is the folder.
        state.settingsFileProblem = .damaged
        state.warnings = []
        for action in [
            DaemonAction.changeSettings(autoReconnect: false), .changeTunnel("t1", saved: true),
        ] {
            XCTAssertEqual(why(action)?.contains("cannot write to its folder"), true)
        }
    }

    func testAPortClosedForItsProgramCanStillBeSaved() throws {
        let state = try Fixtures.state("state-main").changing("t3") {
            $0.status = .closed(.programChanged)
            ($0.program, $0.programBefore, $0.saved) = (nil, nil, false)
        }
        var returnKey = ReturnKey(isTaken: false)
        let tunnel = try XCTUnwrap(state.tunnels.first { $0.id == "t3" })
        let row = TunnelRow(tunnel, in: state, returnKey: &returnKey)
        XCTAssertEqual(row.save.command, .send(.changeTunnel("t3", saved: true)))
        XCTAssertTrue(row.save.isEnabled)
    }

    func testARefusedStartOffersTheFreePort() throws {
        let refusal = Refusal.localPortTaken(usedBy: .tunnel("t2"), freePort: 5434)
        let state = try Fixtures.state("state-main").changing("t1") {
            $0.status = .refused(refusal, sshText: [])
        }
        var model = connected(state)
        model.sent(.start("t1"), id: "a1")
        _ = model.handle(
            .reply("a1", .failed(.refused(refusal, tunnelId: "t1"), sshText: [])))
        XCTAssertNil(model.notice, "the row says it")

        var returnKey = ReturnKey(isTaken: false)
        let tunnel = try XCTUnwrap(state.tunnels.first { $0.id == "t1" })
        let row = TunnelRow(tunnel, in: state, returnKey: &returnKey)
        guard case .ask(let form) = try XCTUnwrap(row.noticeChoices.first).command else {
            return XCTFail("no form")
        }
        XCTAssertEqual(form.field?.value, "5434")
        XCTAssertEqual(form.action(typed: "5434"), .changePort("t1", port: 5434))
    }

    /// The tunnel goes on as before, so no row says it.
    func testARefusalThatNoRowShowsIsTold() throws {
        let state = try Fixtures.state("state-main")
        let refusal = Refusal.localPortTaken(usedBy: .program("vite"), freePort: nil)
        XCTAssertEqual(
            notice(.changePort("t1", port: 7000), .refused(refusal, tunnelId: "t1"), in: state)?
                .plain,
            "Port 7000 on this Mac is used by vite.")
        XCTAssertNil(notice(.start("gone"), .refused(refusal, tunnelId: "gone"), in: state))
    }

    func testATunnelThatNeverLookedNamesNoProgram() throws {
        func text(_ status: TunnelStatus) throws -> String {
            let state = try Fixtures.state("state-main").changing("t1") {
                $0.status = status
                ($0.program, $0.programBefore) = (nil, nil)
            }
            var returnKey = ReturnKey(isTaken: false)
            let tunnel = try XCTUnwrap(state.tunnels.first { $0.id == "t1" })
            return TunnelRow(tunnel, in: state, returnKey: &returnKey).server.line.text
        }
        for status: TunnelStatus in [
            .notRunning, .reconnecting, .opening, .stopped, .refused(.other, sshText: []),
        ] {
            XCTAssertEqual(try text(status), "", "\(status)")
        }
        for status: TunnelStatus in [.open, .checking] {
            XCTAssertEqual(try text(status), "Unknown program", "\(status)")
        }
    }

    func testAStoppedTunnelOnAConnectedHostSaysWhy() throws {
        func words(autoReconnect: Bool) throws -> String? {
            let state = try Fixtures.state("state-main").changing("t1") {
                $0.status = .stopped
                $0.autoReconnect = autoReconnect
            }
            let tunnel = try XCTUnwrap(state.tunnels.first { $0.id == "t1" })
            return TunnelWords(tunnel, in: state, accepted: []).notice
        }
        XCTAssertEqual(
            try words(autoReconnect: false),
            "Its connection was lost, and it does not reconnect by itself.")
        XCTAssertNil(try words(autoReconnect: true))
    }
}
