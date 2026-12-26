import XCTest

@testable import ForwardPortCore

/// The file of added hosts that cannot be used, and what keeps a host from being removed.
final class HostsTests: XCTestCase {
    private static let newer =
        "Your list of added hosts is from a newer version of Forward Port, so added hosts are not "
        + "listed and hidden hosts show again. It is safe. Run macos/fwd-install-app to update "
        + "this app."
    private static let fixture = "state-added-hosts-need-newer-build"

    func testSaysThatTheAddedHostsCannotBeUsed() throws {
        var state = try Fixtures.state(Self.fixture)
        XCTAssertEqual(state.hostsFileProblem, .needsNewerBuild)
        XCTAssertEqual(HostList(state, clientId: "c1").banners.map(\.text), [Self.newer])

        state.hostsFileProblem = .damaged
        XCTAssertEqual(
            HostList(state, clientId: "c1").banners.map(\.text),
            [
                "The file hosts.json in the state folder of Forward Port cannot be read, so the "
                    + "hosts you added are not listed and hidden hosts show again. It is left as "
                    + "it is."
            ])
        XCTAssertNil(try Fixtures.state("state-main").hostsFileProblem)
    }

    func testAProblemThisBuildDoesNotKnowReadsAsDamaged() throws {
        let read = try JSONDecoder().decode([FileProblem].self, from: Data(#"["x"]"#.utf8))
        XCTAssertEqual(read, [.damaged])
    }

    func testSwitchesOffAddingAndHiding() throws {
        let state = try Fixtures.state(Self.fixture)
        let why = "The list of added hosts is from a newer version."
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        XCTAssertEqual(model.addHost?.isEnabled, false)
        XCTAssertEqual(model.addHost?.why, why)

        let host = try XCTUnwrap(HostDetail("h1", in: state, clientId: "c1"))
        XCTAssertTrue(host.menu.contains(.unavailable(title: "Hide Host", why: why)))
        XCTAssertFalse(
            host.menu.compactMap(\.command).contains(.send(.hideHost("h1", hidden: true))))

        // A window that was open already, also by Return.
        _ = model.perform(.addHost)
        model.newHost.name = "spruce-api"
        XCTAssertEqual(model.addHostWindow?.problem?.text, Self.newer)
        XCTAssertEqual(model.addHostWindow?.choices.map(\.isEnabled), [true, false])
        XCTAssertEqual(model.perform(.sendNewHost), [])

        _ = model.openSettings()
        XCTAssertEqual(model.settingsWindow?.daemon?.noHidden, Self.newer)
    }

    func testCannotSaveDoesNotBlameTheFolderThen() throws {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try Fixtures.state(Self.fixture)))
        let action = DaemonAction.hideHost("h1", hidden: true)
        model.sent(action, id: "a1")
        _ = model.handle(.reply("a1", .failed(.cannotSave, sshText: [])))
        XCTAssertEqual(model.notice?.text, "Nothing was done. " + Self.newer)
    }

    func testARefusedRemoveNamesTheLikelyReason() throws {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try Fixtures.state("state-host-added")))
        model.sent(.removeHost("h12"), id: "a1")
        _ = model.handle(.reply("a1", .failed(.notPossible, sshText: [])))
        XCTAssertEqual(model.notice?.text, "Another host may connect through it.")
    }

    func testSaysWhyAHostCannotBeRemoved() throws {
        let added = try Fixtures.state("state-host-added")
        func entry(_ state: DaemonState) throws -> MenuEntry {
            try XCTUnwrap(HostDetail("h12", in: state, clientId: "c1")?.menu.last)
        }
        func off(_ why: String) -> MenuEntry { .unavailable(title: "Remove Host", why: why) }
        let remove = MenuEntry.item("Remove Host", .send(.removeHost("h12")))
        let idle = added.changing("h12") { $0.connection = .notConnected }
        XCTAssertEqual(try entry(idle), remove)

        XCTAssertEqual(
            try entry(added.changing("h12") { $0.connection = .connected(responseMs: 5) }),
            off("Disconnect it before you remove it."))
        XCTAssertEqual(
            try entry(added.changing("h12") { $0.connection = .connecting }),
            off("It is connecting. Cancel that first."))

        var tunnelled = idle
        var tunnel = try XCTUnwrap(try Fixtures.state("state-main").tunnels.first)
        tunnel.hostId = "h12"
        tunnel.status = .open
        tunnelled.tunnels.append(tunnel)
        XCTAssertEqual(try entry(tunnelled), off("Stop its tunnels before you remove it."))
        tunnelled.tunnels[tunnelled.tunnels.count - 1].status = .stopped
        XCTAssertEqual(try entry(tunnelled), remove)

        let name = try XCTUnwrap(idle.host("h1")?.name)
        for jump in ["h12", "me@h12:2222", "ssh://me@h12", "[h12]:22", "other,h12"] {
            let through = idle.changing("h1") { $0.target?.jumpHost = jump }
            XCTAssertEqual(
                try entry(through), off("\u{2068}\(name)\u{2069} connects through it."), jump)
        }
    }
}
