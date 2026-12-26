import Foundation
import XCTest

@testable import ForwardPortCore

final class ScreenTests: XCTestCase {
    private func host(
        _ id: HostId, _ state: DaemonState,
        _ change: (inout HostDetail.Input) -> Void = { _ in }
    ) throws -> HostDetail {
        var input = HostDetail.Input()
        change(&input)
        return try XCTUnwrap(HostDetail(id, in: state, clientId: "c1", input: input))
    }

    func testDraw() throws {
        guard let names = ProcessInfo.processInfo.environment["FWD_DRAW"] else {
            throw XCTSkip("only to read the screens")
        }
        for name in names.split(separator: ",") {
            let state = try Fixtures.state(String(name))
            print("=====", name)
            print(Drawing.text(HostList(state, clientId: "c1")))
            let shown = state.hosts.filter {
                $0.connection != .notConnected || !state.tunnels(of: $0.id).isEmpty
            }
            for remote in shown.prefix(3) {
                for side in HostDetail.Side.allCases {
                    print("-----")
                    print(Drawing.text(try host(remote.id, state) { $0.side = side }))
                }
            }
            print("-----")
            print(Drawing.text(TunnelList(state)))
        }
    }

    private func tunnels(_ id: HostId, _ state: DaemonState) throws -> [TunnelRow] {
        try XCTUnwrap(host(id, state).tunnels).rows
    }

    private func notice(_ change: (inout Tunnel) -> Void) throws -> String? {
        let state = try Fixtures.state("state-main").changing("t3", change)
        return try tunnels("h1", state)[2].notice
    }

    func testAClosedPortSaysAnotherProgramOnlyWhenOneIsKnown() throws {
        func closed(_ program: String?, _ before: String?) throws -> String? {
            try notice {
                $0.status = .closed(.programChanged)
                $0.program = program
                $0.programBefore = before
                $0.localPort = 5173
            }
        }
        let rest = "was open to anyone, so Forward Port closed it until you choose."
        XCTAssertEqual(
            try closed("vite", "node")?.plain,
            "vite now uses port 5173 on this Mac, in place of node. Port 3000 \(rest)")
        XCTAssertEqual(
            try closed(nil, nil)?.plain,
            "Forward Port does not know which program port 5173 on this Mac is meant for. Port "
                + "3000 on atlas-staging would be open to anyone, so it stays closed until you "
                + "choose.")
    }

    // MARK: what holds on every screen

    /// Every tunnel that is or may be open to anyone says so in all three places, whatever
    /// else is wrong with it.
    func testOpenToAnyoneIsAlwaysShown() throws {
        var states = try Fixtures.states()
        let main = try Fixtures.state("state-main")
        let every: [TunnelStatus] = [
            .opening, .checking, .open, .reconnecting, .closed(.programChanged),
            .closed(.cannotTell(.noScan)), .refused(.other, sshText: []), .stopped, .notRunning,
        ]
        for status in every {
            for who in [WhoCanConnect.anyone, .notConfirmed] {
                for connection in [Connection.connected(responseMs: 1), .needsLogin, .dropped] {
                    // The daemon would say so itself; the app does not rely on it.
                    let state = main.changing("t3") {
                        $0.status = status
                        $0.answering = .no
                        $0.needsLook = false
                        $0.direction = .expose(askedFor: .serverOnly, whoCanConnect: who)
                    }.changing("h1") {
                        $0.connection = connection
                        $0.hidden = true
                    }
                    states.append(("\(status) \(who) \(connection)", state))
                }
            }
        }
        var seen = 0
        for (name, state) in states {
            let list = HostList(state, clientId: "c1")
            let rows = TunnelList(state).sections.flatMap(\.rows)
            for tunnel in state.tunnels {
                guard let who = tunnel.whoCanConnect, who == .anyone || who == .notConfirmed
                else { continue }
                if who == .notConfirmed && tunnel.status == .checking { continue }
                seen += 1
                let word = who == .anyone ? "Open to anyone" : "Not confirmed"
                XCTAssertTrue(try XCTUnwrap(list.tunnels).text.contains("open to anyone"), name)
                let row = list.sections.flatMap(\.rows).first { $0.id == tunnel.hostId }
                XCTAssertTrue(
                    try XCTUnwrap(row, name).mark?.contains("open to anyone") == true, name)
                XCTAssertEqual(rows.first { $0.id == tunnel.id }?.server.line, .warning(word), name)
                XCTAssertEqual(
                    try tunnels(tunnel.hostId, state).first { $0.id == tunnel.id }?.server.line,
                    .warning(word), name)
                XCTAssertEqual(MenuBarItem(state, clientId: "c1").status, .problem, name)
                XCTAssertTrue(
                    TunnelList(state).sections[0].title.hasPrefix("Needs a look"), name)
            }
        }
        XCTAssertGreaterThan(seen, 50)
    }

    func testNothingLeftOutIsOpenToAnyoneWithoutAWord() throws {
        var state = try Fixtures.state("state-worst")
        for index in 0..<5 {
            state.tunnels[index].direction = .expose(askedFor: .anyone, whoCanConnect: .anyone)
        }
        let tunnels = try XCTUnwrap(host("h1", state).tunnels)
        XCTAssertEqual(tunnels.rows.count, 3)
        XCTAssertEqual(tunnels.showAll?.title, "Show All 12 Tunnels, 2 open to anyone")
    }

    func testAllWordsAreFitToRead() throws {
        for (name, state) in try Fixtures.states() {
            var texts = [
                Drawing.text(HostList(state, clientId: "c1")),
                Drawing.text(HostList(state, clientId: nil, filter: "no such host")),
                Drawing.text(TunnelList(state)),
            ]
            for remote in state.hosts {
                texts.append(Drawing.text(TunnelList(state, host: remote.id)))
                for side in HostDetail.Side.allCases {
                    let page = try host(remote.id, state) {
                        $0.side = side
                        $0.showsSystemPorts = true
                    }
                    texts.append(Drawing.text(page))
                    if case .ports(let ports) = page.body {
                        XCTAssertEqual(Set(ports.rows.map(\.id)).count, ports.rows.count, name)
                    }
                }
            }
            for text in texts {
                for bad in ["nil", "Optional", "\u{2014}", "  (", "()", "1 tunnels", "1 hosts"] {
                    XCTAssertFalse(text.contains(bad), "\(name): \(bad) in \(text)")
                }
            }
        }
    }

    // MARK: host list

    func testHostsAreInGroups() throws {
        let list = HostList(try Fixtures.state("state-hosts-dropped"), clientId: "c1")
        XCTAssertEqual(
            list.sections.map(\.title),
            ["Needs login", "Disconnected", "Connected", "Other hosts (6)"])
        XCTAssertEqual(list.tunnels, .warning("4 stopped, 1 active"))
        XCTAssertEqual(list.sections[0].rows[0].detail, "3 tunnels: 5432, 6379, 3000")
        XCTAssertNil(list.sections[0].rows[0].mark)
        XCTAssertNil(list.message)
    }

    func testHostListOfTheMainState() throws {
        let list = HostList(try Fixtures.state("state-main"), clientId: "c1")
        XCTAssertEqual(list.tunnels, .plain("4 active, 2 not running"))
        XCTAssertEqual(list.sections.map(\.title), ["Connected", "Other hosts (7)"])
        XCTAssertEqual(list.sections[1].rows.last?.status, .bad("Unreachable"))
        XCTAssertEqual(list.sections[1].rows[4].detail.plain, "Through edge-gate")
        XCTAssertEqual(list.sections[1].rows[4].status, .plain("Not checked"))
        XCTAssertFalse(list.sections[1].rows.contains { $0.name == "code-forge" }, "is hidden")
    }

    func testAHostThatWaitsComesFirstAmongTheOthers() throws {
        var list = HostList(try Fixtures.state("state-login-in-menu-bar"), clientId: "c1")
        XCTAssertEqual(list.sections.last?.rows.first?.status, .login("Waiting for login"))
        list = HostList(try Fixtures.state("state-login-in-menu-bar"), clientId: "c9")
        XCTAssertEqual(list.sections.last?.rows.first?.status, .waiting("Logging in"))
        list = HostList(try Fixtures.state("state-host-key-changed-port"), clientId: "c1")
        XCTAssertEqual(list.sections.last?.rows.first?.status, .bad("Blocked"))
    }

    func testBanners() throws {
        func banners(_ name: String) throws -> [String] {
            HostList(try Fixtures.state(name), clientId: "c1").banners.map(\.text)
        }
        XCTAssertEqual(
            try banners("state-local-network"),
            [
                "macOS may be blocking the local network for Forward Port. 3 hosts could not be "
                    + "checked."
            ])
        XCTAssertEqual(
            HostList(try Fixtures.state("state-local-network"), clientId: "c1").banners[0].choice,
            Choice("Open System Settings", .openNetworkSettings))
        XCTAssertEqual(
            try banners("state-network-changed"), ["The network changed. Reconnecting 4 tunnels."])
        XCTAssertEqual(try banners("state-reconnecting"), [])
        XCTAssertTrue(try banners("state-login-shell-failed")[0].contains("within 10 seconds"))
        let two = try banners("state-saved-tunnels-need-newer-build")
        XCTAssertEqual(two.count, 2)
        XCTAssertTrue(two[0].contains("newer version of Forward Port"))
    }

    func testEmptyHostLists() throws {
        let none = HostList(try Fixtures.state("state-no-hosts"), clientId: "c1")
        XCTAssertEqual(none.message?.title, "No hosts yet")
        XCTAssertEqual(none.message?.choices.map(\.command), [.addHost])
        XCTAssertNil(none.tunnels)

        var state = try Fixtures.state("state-worst")
        let one = HostList(state, clientId: "c1", filter: "EU-central-1.northwind")
        XCTAssertEqual(one.sections.map(\.rows.count), [1, 2])
        XCTAssertEqual(one.sections.last?.title, "Other hosts (2)")
        let nothing = HostList(state, clientId: "c1", filter: "larch-nothing")
        XCTAssertEqual(nothing.message?.title, "No host matches “larch-nothing”")
        XCTAssertEqual(nothing.tunnels, .warning("1 open to anyone"), "stays in sight")

        state.tunnels = []
        for index in state.hosts.indices { state.hosts[index].hidden = true }
        let hidden = HostList(state, clientId: "c1").message
        XCTAssertEqual(hidden?.title, "All hosts are hidden")
        XCTAssertEqual(hidden?.choices.map(\.command), [.openSettings])
    }

    func testAHostWhoseSettingsAreNotRead() throws {
        let state = try Fixtures.state("state-main").changing("h11") { $0.hidden = false }
        let row = HostList(state, clientId: "c1").sections[1].rows.last
        XCTAssertEqual(row?.detail, "Settings not read")
        XCTAssertEqual(row?.status, .plain("Not checked"))
    }

    // MARK: tunnels

    func testWhoCanConnectAndAnAnswerStaySeparate() throws {
        let rows = try tunnels("h1", try Fixtures.state("state-program-stopped"))
        XCTAssertEqual(rows[0].thisMac.line, .warning("No answer"))
        XCTAssertEqual(rows[0].server.line, .warning("Open to anyone"))
        XCTAssertEqual(
            rows[0].notice?.plain,
            "python3 has stopped on this Mac, but port 4000 on atlas-staging is still open to "
                + "anyone.")
        XCTAssertEqual(rows[1].thisMac.line, .good("Listening"))
        XCTAssertEqual(rows[1].server.line, .warning("No answer"))
        XCTAssertEqual(rows[2].thisMac.line, .warning("No answer"))
        XCTAssertEqual(rows[2].server.line, .good("Server only"))
    }

    func testCheckingBeforeAndAfterThePortOpens() throws {
        let before = try tunnels("h1", try Fixtures.state("state-expose-checking"))[0]
        XCTAssertEqual(before.server.line, .waiting("Not open yet"))
        XCTAssertEqual(
            before.notice?.plain,
            "Checking who could connect to port 3000 on atlas-staging. Nothing is open yet.")
        XCTAssertEqual(before.main?.title, "Cancel")
        let after = try tunnels("h1", try Fixtures.state("state-expose-confirming"))[0]
        XCTAssertEqual(after.server.line, .waiting("Checking"))
        XCTAssertEqual(after.notice, "The port is open. Checking who can connect.")
    }

    func testAClosedTunnelAsksAndKeepsClosedByDefault() throws {
        let rows = try tunnels("h1", try Fixtures.state("state-expose-closed"))
        XCTAssertNil(rows[0].main)
        XCTAssertEqual(rows[0].noticeChoices.map(\.title), ["Open to Anyone", "Keep Closed"])
        XCTAssertEqual(rows[0].noticeChoices.map(\.isDefault), [false, true])
        XCTAssertEqual(
            rows[0].noticeChoices.map(\.command),
            [
                .send(.allowAnyone("t3", program: ShownProgram(name: "node"))), .send(.stop("t3")),
            ])
        XCTAssertEqual(rows[1].noticeChoices.map(\.title), ["Open Anyway", "Keep Closed"])
    }

    /// The buttons that Return may press, in the order of the page.
    private func defaults(_ page: HostDetail) -> [String] {
        var choices = page.tunnels?.rows.flatMap(\.noticeChoices) ?? []
        var forward = false
        switch page.body {
        case .message(let message): choices += message.choices
        case .byNumber(let form):
            choices += form.others
            forward = form.forwardIsDefault
        case .ports: break
        }
        return choices.filter(\.isDefault).map(\.title) + (forward ? ["Forward"] : [])
    }

    func testReturnPressesOneButtonAtMost() throws {
        for (name, state) in try Fixtures.states() {
            for remote in state.hosts {
                for side in HostDetail.Side.allCases {
                    let page = try host(remote.id, state) { $0.side = side }
                    XCTAssertLessThanOrEqual(defaults(page).count, 1, name)
                }
            }
            let rows = TunnelList(state).sections.flatMap(\.rows)
            XCTAssertLessThanOrEqual(
                rows.flatMap(\.noticeChoices).filter(\.isDefault).count, 1, name)
        }
        let closed = try Fixtures.state("state-expose-closed")
        XCTAssertEqual(defaults(try host("h1", closed)), ["Keep Closed"])
        // Return belongs to the field the user types in.
        XCTAssertEqual(defaults(try host("h1", closed) { $0.filter = "80" }), [])
        XCTAssertEqual(
            TunnelList(closed, filter: "4000").sections[0].rows[0].noticeChoices
                .map(\.isDefault), [false, false])
        let remote = try XCTUnwrap(closed.host("h1"))
        let port = ListeningPort(port: 80, addresses: [], program: nil, system: false)
        XCTAssertEqual(
            defaults(try host("h1", closed) { $0.form = .chooseLocalPort(remote, port) }), [])

        // A closed tunnel above the two fields for a port by number.
        let byNumber = closed.changing("h1") { $0.scan = .noTool }
        XCTAssertEqual(defaults(try host("h1", byNumber)), ["Keep Closed"])
        XCTAssertEqual(defaults(try host("h1", byNumber) { $0.serverPort = "5" }), ["Forward"])
        // Going on after a changed host key is never one key away: this only opens a window.
        let changed = try Fixtures.state("state-host-key-changed")
        XCTAssertEqual(defaults(try host("h1", changed)), ["Show Details…"])
        for (reason, expected) in [
            (ConnectFailure.hostKeyChanged, []), (.unreachable, ["Try Again"]),
        ] {
            let failed = changed.changing("h1") { $0.connection = .failed(reason, sshText: []) }
            XCTAssertEqual(defaults(try host("h1", failed)), expected)
        }

        let alone = try Fixtures.state("state-no-scan-tool")
        XCTAssertEqual(defaults(try host("h5", alone)), ["Forward"])
    }

    func testRefusedTunnelsOfferAnotherPort() throws {
        let state = try Fixtures.state("state-expose-refused")
        let rows = try tunnels("h1", state)
        XCTAssertEqual(
            rows.map(\.notice).map { $0?.plain },
            [
                "Port 3100 on atlas-staging is already used by grafana.",
                "Port 4001 on atlas-staging is already used by another program.",
                "Ports below 1024 on atlas-staging need a root login. You are logged in as "
                    + "deploy.",
            ])
        XCTAssertEqual(rows[0].main?.command, .send(.start("t3")))
        guard case .ask(let form) = rows[0].noticeChoices.first?.command else {
            return XCTFail("no form")
        }
        XCTAssertEqual(form.field, .init(label: "Server port", value: "3100"))
        XCTAssertEqual(form.action(typed: "3200"), .changePort("t3", port: 3200))
        XCTAssertEqual(form.confirm, "Expose")
        XCTAssertTrue(form.confirmIsDefault)
        let anyone = try tunnels(
            "h1",
            state.changing("t3") {
                $0.direction = .expose(askedFor: .anyone, whoCanConnect: .nobody)
            })
        guard case .ask(let risky) = anyone[0].noticeChoices.first?.command else {
            return XCTFail("no form")
        }
        XCTAssertEqual(risky.confirm, "Open to Anyone")
        XCTAssertFalse(risky.confirmIsDefault, "Return must cancel")
        XCTAssertEqual(
            risky.text.plain,
            "Port 3100 on atlas-staging is already used by grafana. Anyone who can reach "
                + "atlas-staging will be able to connect to the new port. It leads to node on port "
                + "3000 on this Mac.")
        let open = try host("h1", state) { $0.form = form }
        XCTAssertEqual(open.tunnels?.rows.map { $0.form != nil }, [true, false, false])

        let no = try tunnels("h1", try Fixtures.state("state-expose-server-said-no"))[0]
        XCTAssertEqual(no.noticeChoices, [])
        XCTAssertEqual(
            no.sshText, ["Error: remote port forwarding failed for listen port 3000"])
    }

    func testARefusedForwardOffersTheFreePort() throws {
        let state = try Fixtures.state("state-main").changing("t2") {
            $0.status = .refused(
                .localPortTaken(usedBy: .tunnel("t1"), freePort: 16379), sshText: [])
        }
        let row = try tunnels("h1", state)[1]
        XCTAssertEqual(
            row.notice?.plain,
            "Port 6379 on this Mac is used by the tunnel to atlas-staging. 16379 is free.")
        guard case .ask(let form) = row.noticeChoices.first?.command else {
            return XCTFail("no form")
        }
        XCTAssertEqual(form.field?.value, "16379")
        XCTAssertEqual(form.confirm, "Forward")
    }

    func testSentencesOfAnOpenExpose() throws {
        XCTAssertNil(try notice { _ in })
        XCTAssertNil(
            try notice { $0.direction = .expose(askedFor: .anyone, whoCanConnect: .anyone) })
        XCTAssertEqual(
            try notice { $0.direction = .expose(askedFor: .serverOnly, whoCanConnect: .anyone) }?
                .plain,
            "You asked for server only, but port 3000 on atlas-staging is open to anyone.")
        XCTAssertEqual(
            try notice {
                $0.direction = .expose(askedFor: .serverOnly, whoCanConnect: .notConfirmed)
            }?.plain,
            "The scan cannot tell who can connect to port 3000 on atlas-staging. Treat it as "
                + "open to anyone.")
        XCTAssertEqual(
            try notice {
                $0.status = .reconnecting
                $0.direction = .expose(askedFor: .anyone, whoCanConnect: .anyone)
            }?.plain, "Port 3000 on atlas-staging may still be open to anyone.")
        XCTAssertEqual(
            try notice {
                $0.program = nil
                $0.answering = .no
            },
            "The program has stopped on this Mac. The tunnel is still open, but nothing answers "
                + "on port 3000.")
    }

    func testANewProgramIsShownUntilTheUserHasReadIt() throws {
        let state = try Fixtures.state("state-program-changed")
        let row = try tunnels("h1", state)[1]
        XCTAssertEqual(
            row.notice?.plain,
            "deno now answers on port 3000 of this Mac. It was node when you exposed it.")
        guard case .acceptProgram(let change) = row.noticeChoices.first?.command else {
            return XCTFail("no button")
        }
        func read(_ state: DaemonState) throws -> String? {
            try XCTUnwrap(host("h1", state) { $0.accepted = [change] }.tunnels).rows[1].notice
        }
        XCTAssertNil(try read(state))
        XCTAssertNotNil(try read(state.changing("t3") { $0.program = "bun" }))
    }

    func testMenusOfTunnels() throws {
        let rows = TunnelList(try Fixtures.state("state-main")).sections.flatMap(\.rows)
        XCTAssertEqual(rows[0].flags, "Starts at login, reconnects")
        XCTAssertEqual(
            rows[0].menu,
            [
                .item("Copy “localhost:5432”", .copy("localhost:5432")),
                .item("Open in Browser", .openInBrowser(URL(string: "http://localhost:5432")!)),
                .divider,
                .item(
                    "Start at Login", .send(.changeTunnel("t1", startAtLogin: false)), isOn: true),
                .item(
                    "Reconnect Automatically", .send(.changeTunnel("t1", autoReconnect: false)),
                    isOn: true),
                .divider,
                .item("Remove from Saved", .send(.changeTunnel("t1", saved: false))),
            ])
        XCTAssertEqual(
            rows[1].menu.last, .item("Save Tunnel", .send(.changeTunnel("t2", saved: true))))
        XCTAssertEqual(rows[4].main?.command, .send(.start("t5")))
    }

    func testTunnelsWithProblemsComeFirst() throws {
        let state = try Fixtures.state("state-problems")
        let list = TunnelList(state)
        XCTAssertEqual(
            list.sections.map(\.title),
            ["Needs a look (3)", "Active (3)", "Saved, not running (1)"])
        XCTAssertEqual(list.sections[0].rows.map(\.id), ["t7", "t3", "t2"])
        XCTAssertEqual(
            list.scopes.map(\.title), ["All Hosts", "atlas-staging", "pine-metrics", "birch-web-1"])

        let pine = TunnelList(state, host: "h2")
        XCTAssertEqual(pine.scope.title, "pine-metrics")
        XCTAssertEqual(pine.sections.flatMap(\.rows).map(\.id), ["t8", "t4"])
        XCTAssertEqual(
            TunnelList(state, filter: "redis").sections.flatMap(\.rows).map(\.id), ["t2"])
        XCTAssertEqual(TunnelList(state, filter: "mysql").message?.title, "No match for “mysql”")
        XCTAssertEqual(TunnelList(state, host: "gone").scope.title, "All Hosts")
        XCTAssertEqual(
            TunnelList(state, host: "h4").message?.title.plain, "No tunnels to birch-web-2")
        XCTAssertEqual(
            TunnelList(try Fixtures.state("state-no-tunnels")).message?.title, "No tunnels yet")
    }

    // MARK: one host

    /// Stops a test whose page is not the kind it reads.
    private struct WrongPage: Error {}

    private func message(_ page: HostDetail) throws -> Message {
        guard case .message(let message) = page.body else {
            XCTFail("no message on the page of \(page.name)")
            throw WrongPage()
        }
        return message
    }

    func testPortsOfTheServerAndOfThisMac() throws {
        let state = try Fixtures.state("state-main")
        let server = try host("h1", state)
        XCTAssertEqual(server.tabs.map(\.title), ["Server Ports (14)", "This Mac’s Ports (4)"])
        XCTAssertEqual(server.status, .good("Connected, 24 ms"))
        XCTAssertEqual(server.scanned?.text(now: Fixtures.now), "Scanned 8 s ago")
        guard case .ports(let ports) = server.body else { return XCTFail("no ports") }
        XCTAssertEqual(ports.rows[5].tunnel, .good("At localhost:5432"))
        XCTAssertNil(ports.rows[5].main)
        XCTAssertEqual(
            ports.rows[3].main?.command,
            .send(.forward("h1", serverPort: 3100, localPort: 3100)))
        XCTAssertNil(ports.system)

        let mac = try host("h1", state) { $0.side = .thisMac }
        guard case .ports(let ports) = mac.body else { return XCTFail("no ports") }
        XCTAssertEqual(ports.rows.map(\.port), ["3000", "4000", "8025", "8080"])
        XCTAssertEqual(ports.rows[0].tunnel, .good("Server only, port 3000"))
        XCTAssertEqual(
            ports.rows[1].main?.command,
            .send(.expose("h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly)))
        XCTAssertEqual(ports.system?.title, "Show 2 System Ports")
        guard case .ask(let form) = ports.rows[1].menu.compactMap(\.command)[1] else {
            return XCTFail("opens without asking")
        }
        XCTAssertFalse(form.confirmIsDefault)
        XCTAssertEqual(
            form.action(),
            .expose(
                "h1", localPort: 4000, serverPort: 4000, openTo: .anyone,
                program: ShownProgram(name: "python3")))
    }

    func testTheFilterAlsoFindsHiddenPorts() throws {
        let state = try Fixtures.state("state-main")
        func ports(_ filter: String, _ system: Bool = false) throws -> HostDetail.Body {
            try host("h1", state) {
                $0.side = .thisMac
                $0.filter = filter
                $0.showsSystemPorts = system
            }.body
        }
        guard case .ports(let found) = try ports("RAPPORT") else { return XCTFail("not found") }
        XCTAssertEqual(found.rows.map(\.port), ["49152"])
        XCTAssertNil(found.system)
        guard case .ports(let all) = try ports("", true) else { return XCTFail("no ports") }
        XCTAssertEqual(all.rows.count, 6)
        XCTAssertEqual(all.system?.title, "Hide System Ports")
        guard case .message(let none) = try ports("mysql") else { return XCTFail("a match") }
        XCTAssertEqual(none.title, "No match for “mysql”")
    }

    func testTwoProgramsOnOnePort() throws {
        var state = try Fixtures.state("state-same-port-twice")
        state = state.changing("t4") {
            $0.serverPort = 8080
            $0.program = "java"
        }
        guard case .ports(let ports) = try host("h2", state).body else { return XCTFail("none") }
        let rows = ports.rows.filter { $0.port == "8080" }
        XCTAssertEqual(rows.map(\.program), ["java", "node"])
        XCTAssertEqual(rows.map { $0.tunnel != nil }, [true, false])
        XCTAssertEqual(rows[1].detail.plain, "ssh reaches java on port 8080, not this one")
        XCTAssertEqual(
            rows[1].detailHelp.plain, "ssh reaches java on port 8080, not this one\n192.0.2.40")
        // Not told apart: both say it.
        guard
            case .ports(let ports) = try host(
                "h2", state.changing("t4") { $0.program = nil }
            ).body
        else { return XCTFail("none") }
        XCTAssertEqual(ports.rows.filter { $0.port == "8080" && $0.tunnel != nil }.count, 2)
        // The very same line twice is still two rows.
        let twice = state.changing("h2") {
            guard case .done(let at, let ports, let out, _) = $0.scan else { return }
            $0.scan = .done(scannedAt: at, ports: ports + ports, portsLeftOut: out)
        }
        guard case .ports(let ports) = try host("h2", twice).body else { return XCTFail("none") }
        XCTAssertEqual(Set(ports.rows.map(\.id)).count, 6)
    }

    func testAPortThatSshDoesNotReach() throws {
        let state = try Fixtures.state("state-same-port-twice")
        func rows(_ state: DaemonState, form: PortForm? = nil) throws -> [HostDetail.PortRow] {
            let page = try host("h2", state) { $0.form = form }
            guard case .ports(let ports) = page.body else {
                XCTFail("no ports")
                throw WrongPage()
            }
            return ports.rows.filter { $0.port == "8080" }
        }
        let found = try rows(state)
        XCTAssertEqual(found.map(\.isNotReached), [false, true])
        XCTAssertEqual(found[0].detail, "127.0.0.1")
        XCTAssertNotNil(found[0].main)
        XCTAssertNil(found[1].main)
        XCTAssertEqual(found[1].menu, [])
        XCTAssertEqual(found[1].detail.plain, "ssh reaches java on port 8080, not this one")

        func changing(_ change: ([ListeningPort]) -> [ListeningPort]) -> DaemonState {
            state.changing("h2") {
                guard case .done(let at, let ports, let out, _) = $0.scan else { return }
                $0.scan = .done(scannedAt: at, ports: change(ports), portsLeftOut: out)
            }
        }
        // The reached one is a system port: hidden on This Mac, still named.
        var hidden = state
        if case .done(let at, var ports, let out, _) = state.localScan {
            ports[0].system = true
            hidden.localScan = .done(scannedAt: at, ports: ports, portsLeftOut: out)
        }
        let local = try host("h2", hidden) { $0.side = .thisMac }
        guard case .ports(let left) = local.body else { return XCTFail("no ports") }
        XCTAssertEqual(
            left.rows.map(\.detail).map(\.plain), ["ssh reaches vite on port 5173, not this one"])

        // The reached one has no name.
        let unnamed = changing { ports in
            ports.map {
                var port = $0
                if port.addresses == ["127.0.0.1"] { port.program = nil }
                return port
            }
        }
        XCTAssertEqual(
            try rows(unnamed)[1].detail, "ssh reaches an unknown program on port 8080, not this one"
        )

        // Without its twin: the port is one of our tunnels.
        let alone = changing { $0.filter { $0.port != 8080 || $0.notReached == true } }
        XCTAssertEqual(
            try rows(alone).map(\.detail),
            ["Port 8080 leads to one of your tunnels, not to this program"])

        // A tunnel on the port: the row shows it, as any other.
        let tunneled = state.changing("t4") {
            $0.serverPort = 8080
            $0.program = nil
        }
        let shown = try rows(tunneled)[1]
        XCTAssertNotNil(shown.tunnel)
        XCTAssertFalse(shown.isNotReached)
        XCTAssertEqual(shown.detail, "192.0.2.40")

        // The form goes to the reached row, also when the other one comes first.
        let turned = changing { $0.reversed() }
        let remote = try XCTUnwrap(turned.host("h2"))
        let port = ListeningPort(
            port: 8080, addresses: ["127.0.0.1"], program: "java", system: false)
        let open = try rows(turned, form: .chooseLocalPort(remote, port))
        XCTAssertEqual(open.map(\.program), ["node", "java"])
        XCTAssertEqual(open.map { $0.form != nil }, [false, true])
    }

    func testAPortThatSshDoesNotReachOnThisMac() throws {
        let state = try Fixtures.state("state-same-port-twice")
        let page = try host("h2", state) { $0.side = .thisMac }
        guard case .ports(let ports) = page.body else { return XCTFail("no ports") }
        XCTAssertEqual(
            ports.rows.map(\.detail).map(\.plain),
            ["127.0.0.1", "ssh reaches vite on port 5173, not this one"])
        XCTAssertEqual(ports.rows.map { $0.main != nil }, [true, false])
    }

    func testUnknownProgramsAndPortsLeftOut() throws {
        let state = try Fixtures.state("state-unknown-programs")
        let page = try host("h1", state)
        guard case .ports(let ports) = page.body else { return XCTFail("no ports") }
        XCTAssertEqual(ports.rows[5].program, "Unknown")
        XCTAssertEqual(ports.rows[5].detail, "127.0.0.1, 5432 is usually postgres")
        XCTAssertEqual(
            page.notes.map(\.plain),
            [
                "Some names are missing because deploy can only see its own programs on this "
                    + "server."
            ])
        XCTAssertEqual(page.tunnels?.empty, "No active tunnels. Forward a port below to start one.")
        let cut = state.changing("h1") {
            guard case .done(let at, let ports, _, _) = $0.scan else { return }
            $0.scan = .done(scannedAt: at, ports: ports, portsLeftOut: 1234)
        }
        XCTAssertEqual(try host("h1", cut).notes.last, "1,234 more ports are not listed.")
        XCTAssertEqual(try host("h1", cut).tabs[0].title, "Server Ports (1248)")
    }

    func testMessagesInPlaceOfPorts() throws {
        for (fixture, id, title, choices) in [
            ("state-needs-login", "h1", "atlas-staging needs you to log in", ["Log In…"]),
            ("state-dropped", "h1", "The connection dropped", ["Reconnect"]),
            ("state-reconnecting", "h1", "Waiting for the connection", []),
            ("state-connecting", "h5", "Connecting to cedar-build", ["Cancel"]),
            (
                "state-login-in-menu-bar", "h1", "atlas-staging is waiting for you",
                ["Show Window"]
            ),
            ("state-login-in-terminal", "h1", "Logging in from the terminal", []),
            ("state-unreachable", "h9", "Cannot reach old-wiki", ["Hide Host", "Try Again"]),
            (
                "state-host-key-changed", "h1", "The host key of atlas-staging changed",
                ["Show Details…"]
            ),
            ("state-scanning", "h1", "Scanning ports", []),
            ("state-no-server-ports", "h5", "No ports found", []),
            ("state-no-shell", "h10", "code-forge has no shell", ["Hide Host"]),
            ("state-main", "h4", "Not connected", ["Connect"]),
        ] as [(String, HostId, String, [String])] {
            let message = try message(host(id, try Fixtures.state(fixture)))
            XCTAssertEqual(message.title.plain, title, fixture)
            XCTAssertEqual(message.choices.map(\.title), choices, fixture)
        }
        XCTAssertEqual(
            try message(
                host("h5", try Fixtures.state("state-no-local-ports")) {
                    $0.side = .thisMac
                }
            ).title, "Nothing to expose")
        XCTAssertEqual(
            try message(host("h9", try Fixtures.state("state-unreachable"))).sshText,
            ["ssh: connect to host 198.51.100.80 port 22: Connection timed out"])
    }

    /// The daemon sends "needs_login" after a first try too, and "dropped" only when automatic
    /// reconnect is off.
    func testOnlyARealDropIsCalledOne() throws {
        let first =
            "Connecting needs your passphrase, a password, a code, or your OK for a new host key. "
            + "Log In… asks for it."
        let again =
            "The connection dropped, and reconnecting needs your passphrase, password or a code."
        let off = "Automatic reconnect is off"

        for (fixture, many, one, none) in [
            (
                "state-needs-login", again + " The tunnels are stopped until then.",
                again + " The tunnel is stopped until then.", first
            ),
            ("state-dropped", off + " for these tunnels.", off + " for this tunnel.", off + "."),
        ] {
            var state = try Fixtures.state(fixture)
            func text() throws -> String { try message(host("h1", state)).text }
            let stopped = state.tunnels.filter { $0.hostId == "h1" && $0.status == .stopped }
            XCTAssertGreaterThan(stopped.count, 1, fixture)
            XCTAssertEqual(try text(), many, fixture)
            state.tunnels.removeAll { $0.hostId == "h1" && $0.id != stopped[0].id }
            XCTAssertEqual(try text(), one, fixture)
            // A saved tunnel that nobody started proves no connection.
            let place = try XCTUnwrap(state.tunnels.firstIndex { $0.hostId == "h1" })
            state.tunnels[place].status = .notRunning
            XCTAssertEqual(try text(), none, fixture)
            state.tunnels.remove(at: place)
            XCTAssertEqual(try text(), none, fixture)
        }
    }

    /// While somebody logs in, the daemon says so and not "needs_login".
    func testALoginRunningElsewhereIsNotAskedForAgain() throws {
        let page = try host("h1", try Fixtures.state("state-login-in-terminal"))
        let shown = try message(page)
        XCTAssertEqual(shown.title, "Logging in from the terminal")
        XCTAssertEqual(
            shown.text,
            "Finish the login there. If the terminal version closes, the login is "
                + "cancelled.")
        XCTAssertEqual(shown.choices, [])
    }

    /// A message must not take the tunnels off the page.
    func testTunnelsStayAboveAMessage() throws {
        let page = try host("h1", try Fixtures.state("state-host-key-changed"))
        XCTAssertEqual(page.tabs, [])
        XCTAssertNil(page.tunnels)
        let state = try Fixtures.state("state-main").changing("h1") {
            $0.connection = .failed(.loginRefused, sshText: [])
        }
        XCTAssertEqual(try host("h1", state).tunnels?.rows.count, 3)
    }

    func testForwardingByNumber() throws {
        let page = try host("h5", try Fixtures.state("state-no-scan-tool"))
        guard case .byNumber(let form) = page.body else { return XCTFail("no form") }
        XCTAssertEqual(form.title.plain, "Cannot scan cedar-build")
        XCTAssertEqual(page.scanned?.text(now: 0), "Not scanned")
        XCTAssertEqual(
            form.action(serverPort: " 5432 ", localPort: "15432"),
            .forward("h5", serverPort: 5432, localPort: 15432))
        for wrong in ["", "0", "65536", "-1", "+80", "80a", "٨٠"] {
            XCTAssertNil(form.action(serverPort: wrong, localPort: "80"), wrong)
        }
        let failed = try host("h2", try Fixtures.state("state-scan-failed"))
        guard case .byNumber(let form) = failed.body else { return XCTFail("no form") }
        XCTAssertEqual(form.sshText, ["bash: fork: Cannot allocate memory"])
    }

    func testMenuOfAHost() throws {
        func titles(_ id: HostId, _ name: String) throws -> [String] {
            try host(id, try Fixtures.state(name)).menu.compactMap(\.title)
        }
        XCTAssertEqual(
            try titles("h1", "state-main"), ["Disconnect and Stop 3 Tunnels", "Hide Host"])
        XCTAssertEqual(
            try titles("h2", "state-main"), ["Disconnect and Stop 1 Tunnel", "Hide Host"])
        XCTAssertEqual(try titles("h12", "state-host-added"), ["Hide Host", "Remove Host"])
        XCTAssertEqual(try titles("h10", "state-main"), ["Show in the List"])
    }

    func testTimeSinceTheScan() {
        func text(_ seconds: Int) -> String {
            HostDetail.scanned(
                .done(scannedAt: 1000, ports: [], portsLeftOut: 0), now: 1000 + seconds)
        }
        XCTAssertEqual(
            [-5, 0, 2, 59, 60, 3599, 7200].map(text),
            [
                "Scanned just now", "Scanned just now", "Scanned 2 s ago", "Scanned 59 s ago",
                "Scanned 1 min ago", "Scanned 59 min ago", "Scanned 2 h ago",
            ])
        XCTAssertEqual(
            [0, 24, 1204, -1_234_567].map(\.grouped), ["0", "24", "1,204", "-1,234,567"])
    }
}

extension MenuEntry {
    var title: String? {
        guard case .item(let title, _, _) = self else { return nil }
        return title
    }

    var command: Command? {
        guard case .item(_, let command, _) = self else { return nil }
        return command
    }
}
