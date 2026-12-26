import Foundation
import XCTest

@testable import ForwardPortCore

final class PopoverModelTests: XCTestCase {
    private func connected(_ name: String = "state-main") throws -> PopoverModel {
        var model = PopoverModel()
        XCTAssertEqual(model.handle(.link(.connected("c1"))), [])
        XCTAssertEqual(model.handle(.state(try Fixtures.state(name))), [])
        XCTAssertNil(model.message)
        return model
    }

    func testDropsTheStateWithTheConnectionAndSaysSo() throws {
        for (link, title, icon) in [
            (.reconnecting(.lost), "Connection lost", .problem),
            (.reconnecting(.handover), "Changing to a newer version", .problem),
            (.updateNeeded(.unreadable), "Update needed", .problem),
            (.updateNeeded(.appIsOlder), "Update needed", .problem),
            (.updateNeeded(.daemonIsOlder), "Update needed", .problem),
            (.failed(.noAnswer), "No answer", .problem),
            (.starting, "Starting", .idle),
        ] as [(Link, String, MenuBarStatus)] {
            var model = try connected()
            _ = model.perform(.showHost("h1"))
            _ = model.handle(.link(link))
            XCTAssertNil(model.state)
            XCTAssertNil(model.hostList)
            XCTAssertNil(model.hostDetail)
            XCTAssertEqual(model.message?.title, title)
            XCTAssertEqual(model.menuBar.status, icon, title)
        }
    }

    func testOnlyADeadEndOffersToTryAgain() {
        let waits: [Link] = [
            .starting, .waitingToTakeOver, .reconnecting(.lost), .reconnecting(.handover),
        ]
        let ends: [Link] = [
            .updateNeeded(.appIsOlder), .updateNeeded(.daemonIsOlder), .updateNeeded(.unreadable),
            .failed(.cannotStart(code: 2)), .failed(.didNotStart("a\nb")), .failed(.noAnswer),
            .failed(.cannotConnect(code: 13)), .failed(.keepsEnding), .failed(.stateTooLong),
        ]
        for link in waits { XCTAssertEqual(link.message.choices, [], "\(link)") }
        for link in ends {
            XCTAssertEqual(link.message.choices.map(\.command), [.tryAgain], "\(link)")
        }
        XCTAssertEqual(Link.failed(.didNotStart("a\nb")).message.sshText, ["a", "b"])
        var model = PopoverModel()
        _ = model.handle(.link(.failed(.noAnswer)))
        XCTAssertEqual(model.perform(.tryAgain), [.connectAgain])
        XCTAssertEqual(model.message?.title, "Starting")
    }

    func testPickingAHostShowsAndConnectsIt() throws {
        var model = try connected()
        XCTAssertEqual(
            model.popover(isShown: true), [.send(.showHost(nil, showsList: true))])
        XCTAssertEqual(
            model.perform(.showHost("h3")), [.send(.showHost("h3")), .send(.connect("h3"))])
        // It is connected already.
        XCTAssertEqual(model.perform(.showHost("h1")), [.send(.showHost("h1"))])
        XCTAssertEqual(model.hostDetail?.name, "atlas-staging")
        XCTAssertEqual(model.popover(isShown: false), [.send(.showHost(nil))])
        XCTAssertEqual(model.popover(isShown: true), [.send(.showHost("h1"))])
        XCTAssertEqual(model.perform(.showTunnels("h1")), [.send(.showHost(nil))])
        XCTAssertEqual(model.tunnelList?.scope.title, "atlas-staging")
    }

    func testSaysWhetherTheListOfHostsIsOnScreen() throws {
        let list = [PopoverModel.Effect.send(.showHost(nil, showsList: true))]
        let not = [PopoverModel.Effect.send(.showHost(nil))]
        // Opened before the first state.
        var model = PopoverModel()
        XCTAssertEqual(model.popover(isShown: true), [])
        _ = model.handle(.link(.connected("c1")))
        XCTAssertEqual(model.handle(.state(try Fixtures.state("state-main"))), list)
        XCTAssertEqual(model.handle(.state(try Fixtures.state("state-main"))), [])
        XCTAssertEqual(model.perform(.showTunnels(nil)), not)
        XCTAssertEqual(model.perform(.showHosts), list)
        XCTAssertEqual(model.popover(isShown: false), not)
        XCTAssertEqual(model.popover(isShown: true), list)
        // Again for a new daemon, but not the start value.
        _ = model.handle(.link(.reconnecting(.lost)))
        _ = model.handle(.link(.connected("c4")))
        XCTAssertEqual(model.handle(.state(try Fixtures.state("state-main"))), list)
        _ = model.popover(isShown: false)
        _ = model.handle(.link(.reconnecting(.lost)))
        _ = model.handle(.link(.connected("c5")))
        XCTAssertEqual(model.handle(.state(try Fixtures.state("state-main"))), [])
    }

    /// A login only starts because the user asked for it.
    func testAFailedHostIsNotTriedAgainByLookingAtIt() throws {
        var model = try connected("state-unreachable")
        XCTAssertEqual(model.perform(.showHost("h9")), [])
        model = try connected("state-needs-login")
        XCTAssertEqual(model.perform(.showHost("h1")), [])
    }

    func testTellsANewDaemonWhichHostIsOnScreen() throws {
        var model = try connected()
        _ = model.popover(isShown: true)
        _ = model.perform(.showHost("h1"))
        XCTAssertEqual(model.handle(.link(.reconnecting(.lost))), [])
        XCTAssertEqual(model.handle(.link(.connected("c4"))), [])
        XCTAssertEqual(
            model.handle(.state(try Fixtures.state("state-main"))), [.send(.showHost("h1"))])
    }

    func testAHostThatLeavesTheListIsLeft() throws {
        var model = try connected("state-host-added")
        _ = model.perform(.showHost("h12"))
        _ = model.handle(.state(try Fixtures.state("state-main")))
        XCTAssertEqual(model.screen, .hosts)
    }

    // MARK: replies

    /// Exposes port 4000 of this Mac and gets the reply of a fixture.
    private func exposed(_ fixture: String) throws -> PopoverModel {
        var model = try connected()
        _ = model.perform(.showHost("h1"))
        model.page.side = .thisMac
        let action = DaemonAction.expose(
            "h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly)
        XCTAssertEqual(model.perform(.send(action)), [.send(action)])
        model.sent(action, id: "a7")
        let (error, text) = try Fixtures.error(fixture)
        _ = model.handle(.reply("a7", .failed(error, sshText: text)))
        return model
    }

    func testAsksBeforeOpeningToAnyone() throws {
        for (fixture, text, confirm) in [
            (
                "reply-would-open-to-anyone",
                "atlas-staging would open port 4000 to anyone. It leads to python3 on port 4000 on this Mac. Nothing is open yet.",
                "Open to Anyone"
            ),
            (
                "reply-cannot-tell",
                "The scan cannot tell who could connect to port 4000 on atlas-staging. It may "
                    + "be open to anyone. It leads to python3 on port 4000 on this Mac. Nothing is open yet.",
                "Open Anyway"
            ),
            (
                "reply-cannot-tell-no-scan",
                "atlas-staging cannot be scanned, so the app cannot check who could connect to "
                    + "port 4000 there. It may be open to anyone. It leads to python3 on port 4000 on this Mac. Nothing is open yet.",
                "Open Anyway"
            ),
        ] {
            var model = try exposed(fixture)
            let form = try XCTUnwrap(model.page.form, fixture)
            XCTAssertEqual(form.text.plain, text)
            XCTAssertEqual(form.confirm, confirm)
            XCTAssertFalse(form.confirmIsDefault, "Return must cancel")
            XCTAssertNil(form.field)
            guard case .ports(let ports) = model.hostDetail?.body else {
                return XCTFail("no ports")
            }
            XCTAssertEqual(ports.rows.filter { $0.form != nil }.map(\.port), ["4000"])
            XCTAssertEqual(
                model.confirmForm(),
                [
                    .send(
                        .expose(
                            "h1", localPort: 4000, serverPort: 4000, openTo: .anyone,
                            program: ShownProgram(name: "python3")))
                ])
            XCTAssertNil(model.page.form)
        }
    }

    func testOffersAnotherLocalPort() throws {
        for (fixture, port, text, free) in [
            (
                "reply-local-port-taken-by-tunnel", 5432,
                "Port 5432 on this Mac is used by the tunnel to atlas-staging. 15432 is free.",
                "15432"
            ),
            (
                "reply-local-port-taken", 8080,
                "Port 8080 on this Mac is used by java. 18080 is free.", "18080"
            ),
            (
                "reply-local-port-needs-admin", 80,
                "Ports below 1024 need an administrator on this Mac. 8081 is free.", "8081"
            ),
        ] as [(String, UInt16, String, String)] {
            var model = try connected()
            _ = model.perform(.showHost("h1"))
            let action = DaemonAction.forward("h1", serverPort: port, localPort: port)
            model.sent(action, id: "a1")
            let (error, ssh) = try Fixtures.error(fixture)
            _ = model.handle(.reply("a1", .failed(error, sshText: ssh)))
            let form = try XCTUnwrap(model.page.form, fixture)
            XCTAssertEqual(form.text.plain, text)
            XCTAssertEqual(form.field, .init(label: "Local port", value: free))
            XCTAssertEqual(model.page.typed, free)
            model.page.typed = "none"
            XCTAssertEqual(model.confirmForm(), [])
            XCTAssertNotNil(model.page.form, "stays for another try")
            XCTAssertEqual(model.page.formProblem, PortForm.wrongPort)
            model.page.typed = "none"
            XCTAssertEqual(model.page.formProblem, PortForm.wrongPort, "the same text again")
            model.page.typed = free
            XCTAssertNil(model.page.formProblem)
            XCTAssertEqual(
                model.confirmForm(),
                [.send(.forward("h1", serverPort: port, localPort: UInt16(free)!))])
        }
    }

    /// The same action again is a double click: its error would be about the first click.
    func testADoubleClickSendsOnce() throws {
        for action in [
            DaemonAction.forward("h1", serverPort: 5432, localPort: 5432), .stop("t1"),
        ] {
            var model = try connected()
            XCTAssertEqual(model.perform(.send(action)), [.send(action)])
            model.sent(action, id: "a1")
            XCTAssertEqual(model.perform(.send(action)), [])
            XCTAssertEqual(model.perform(.send(.stop("t2"))), [.send(.stop("t2"))])
            _ = model.handle(.reply("a1", .done(tunnelId: nil, hostId: nil)))
            XCTAssertNil(model.notice)
            XCTAssertEqual(model.perform(.send(action)), [.send(action)], "after the reply")
        }
        var model = try connected()
        XCTAssertEqual(model.perform(.showHost("h3")), [.send(.connect("h3"))])
        model.sent(.connect("h3"), id: "a1")
        XCTAssertEqual(model.perform(.showHost("h3")), [])
    }

    func testAnotherPortForAnyoneIsNeverTheDefault() throws {
        for (openTo, confirm, isDefault) in [
            (OpenTo.anyone, "Open to Anyone", false), (.serverOnly, "Expose", true),
        ] {
            var model = try connected()
            _ = model.perform(.showHost("h1"))
            model.page.side = .thisMac
            let action = DaemonAction.expose(
                "h1", localPort: 4000, serverPort: 4000, openTo: openTo)
            model.sent(action, id: "a1")
            let error = ActionError.refused(.serverPortTaken(usedBy: .program(nil)), tunnelId: nil)
            _ = model.handle(.reply("a1", .failed(error, sshText: [])))
            let form = try XCTUnwrap(model.page.form)
            XCTAssertEqual(form.confirm, confirm)
            XCTAssertEqual(form.confirmIsDefault, isDefault)
            XCTAssertEqual(
                form.text.plain.contains(
                    " Anyone who can reach atlas-staging will be able to connect to the new "
                        + "port."), !isDefault)
            model.page.typed = "4001"
            XCTAssertEqual(
                model.confirmForm(),
                [.send(.expose("h1", localPort: 4000, serverPort: 4001, openTo: openTo))])
        }
    }

    func testAQuestionAboutAPortThatIsNotListedIsAboveTheList() throws {
        var model = try connected()
        _ = model.perform(.showHost("h1"))
        let action = DaemonAction.forward("h1", serverPort: 7777, localPort: 80)
        model.sent(action, id: "a1")
        _ = model.handle(
            .reply(
                "a1",
                .failed(
                    .refused(.localPortNeedsAdmin(freePort: nil), tunnelId: nil), sshText: [])))
        XCTAssertEqual(model.hostDetail?.form?.field?.value, "80")
        model.page.side = .thisMac
        XCTAssertNil(model.hostDetail?.form)
    }

    func testForwardsByNumber() throws {
        var model = try connected("state-no-scan-tool")
        _ = model.perform(.showHost("h5"))
        model.page.serverPort = "5432"
        XCTAssertEqual(model.forwardByNumber(), [])
        XCTAssertEqual(model.page.numberProblem, PortForm.wrongPort)
        model.page.serverPort = "5432"
        model.page.localPort = ""
        XCTAssertEqual(model.page.numberProblem, PortForm.wrongPort, "the same text again")
        model.page.localPort = "15432"
        XCTAssertNil(model.page.numberProblem)
        let action = DaemonAction.forward("h5", serverPort: 5432, localPort: 15432)
        XCTAssertEqual(model.forwardByNumber(), [.send(action)])
        XCTAssertEqual(model.page.serverPort, "")
        // The page has no row for the port, so the question goes above the two fields.
        model.sent(action, id: "a1")
        let (error, text) = try Fixtures.error("reply-local-port-taken")
        _ = model.handle(.reply("a1", .failed(error, sshText: text)))
        XCTAssertEqual(model.hostDetail?.form, model.page.form)
        XCTAssertNotNil(model.page.form)
    }

    /// The answer comes later, when the user is somewhere else or already types in a form.
    func testALateQuestionDoesNotTakeTheFormAway() throws {
        var model = try connected()
        _ = model.perform(.showHost("h1"))
        model.page.side = .thisMac
        let action = DaemonAction.expose(
            "h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly)
        let host = try XCTUnwrap(model.state?.host("h1"))
        let port = ListeningPort(port: 8080, addresses: [], program: nil, system: false)
        let open = PortForm.chooseServerPort(host, port)
        let (error, _) = try Fixtures.error("reply-would-open-to-anyone")
        model.sent(action, id: "a1")
        _ = model.perform(.ask(open))
        _ = model.handle(.reply("a1", .failed(error, sshText: [])))
        XCTAssertEqual(model.page.form, open)
        XCTAssertTrue(model.notice?.text.contains("Nothing is open yet") == true)

        _ = model.perform(.showHosts)
        XCTAssertNil(model.notice)
        model.sent(action, id: "a2")
        _ = model.handle(.reply("a2", .failed(error, sshText: [])))
        XCTAssertNil(model.page.form)
        XCTAssertNotNil(model.notice)
    }

    /// Each error of the list says something, or the state shows it.
    func testWordsForEveryError() throws {
        let state = try Fixtures.state("state-main")
        var said: [String] = []
        for step in try Fixtures.steps("list-errors") {
            guard case .reply(_, .failed(let error, let text)) = try step.daemonMessage() else {
                continue
            }
            let notice = Notice(error, sshText: text, to: .connect("h1"), in: state)
            switch error {
            // Depends on the tunnel in the state: `SavedTunnelTests`.
            case .refused: continue
            case .notConnected, .loginCancelled, .needsLogin, .closed:
                XCTAssertNil(notice, "\(error)")
            default:
                said.append(try XCTUnwrap(notice, "\(error)").text)
            }
        }
        XCTAssertEqual(
            said,
            [
                "A login to this host is already open in a command.",
                "That is no longer in the list.",
                "That is not possible right now.",
                "Nothing was done, because Forward Port cannot write to its folder "
                    + "~/.local/state/fwd.",
                "That did not work.",
                "Another host already has this name.",
                "Type an address.",
                "Type a port number from 1 to 65535.",
                "This user is not allowed.",
                "There is no such file.",
                "There is no host with this name.",
                "This time between scans is not allowed.",
            ])
        let refused = Notice(
            .refused(.serverSaidNo, tunnelId: nil), sshText: ["x"],
            to: .expose("h1", localPort: 1, serverPort: 2000, openTo: .anyone), in: state)
        XCTAssertTrue(refused?.text.plain.hasPrefix("atlas-staging refused port 2000") == true)
        XCTAssertEqual(refused?.sshText, ["x"])
    }

    func testActionsWithoutAReplyAreNotForgotten() throws {
        var model = try connected()
        model.sent(.stop("t1"), id: nil)
        XCTAssertEqual(model.notice, .connectionLost)
        model = try connected()
        model.sent(.stop("t1"), id: "a3")
        _ = model.handle(.link(.reconnecting(.lost)))
        XCTAssertEqual(model.notice, .connectionLost)
        // The next click takes it away.
        _ = model.perform(.showHosts)
        XCTAssertNil(model.notice)
    }

    // MARK: icon

    func testTheIconOfEveryState() throws {
        for (name, status) in [
            ("state-main", .active), ("state-no-hosts", .idle), ("state-no-tunnels", .idle),
            ("state-open-to-anyone", .problem), ("state-needs-login", .problem),
            ("state-login-in-menu-bar", .problem), ("state-login-in-terminal", .active),
            ("state-host-key-changed", .problem), ("state-reconnecting", .active),
            ("state-expose-checking", .active), ("state-expose-kept-server-only", .active),
            ("state-program-stopped", .problem),
        ] as [(String, MenuBarStatus)] {
            XCTAssertEqual(try connected(name).menuBar.status, status, name)
        }
        XCTAssertEqual(
            try connected("state-worst").menuBar.label, "Forward Port, 1 open to anyone")
    }

    // MARK: sample data

    func testSampleDataSendsNothing() throws {
        let data = SampleData(folder: Fixtures.folder)
        XCTAssertEqual(data.samples.count, try Fixtures.states().count)
        XCTAssertEqual(data.samples[0].title, "Main")
        XCTAssertTrue(data.samples.contains { $0.title == "Open to anyone" })
        for sample in data.samples {
            let state = try XCTUnwrap(data.state(of: sample), sample.file)
            var model = PopoverModel()
            _ = model.popover(isShown: true)
            _ = model.show(state, sample: sample.title)
            XCTAssertNotNil(model.hostList)
            XCTAssertTrue(model.menuBar.label.contains("sample data"))
            var commands: [Command] = [.tryAgain, .showTunnels(nil), .openAtLogin(true)]
            for host in state.hosts {
                XCTAssertEqual(model.perform(.showHost(host.id)), [])
                let page = try XCTUnwrap(model.hostDetail)
                commands += page.menu.compactMap(\.command) + [page.scanAgain]
            }
            for tunnel in TunnelList(state).sections.flatMap(\.rows) {
                commands += [tunnel.save.command, tunnel.main?.command].compactMap { $0 }
                commands += tunnel.noticeChoices.map(\.command)
                commands += tunnel.menu.compactMap(\.command)
            }
            for command in commands {
                if case .copy = command { continue }
                XCTAssertEqual(model.perform(command), [], "\(command)")
            }
            XCTAssertEqual(model.popover(isShown: true), [])
            // A late event of the real daemon changes nothing.
            _ = model.handle(.link(.reconnecting(.lost)))
            XCTAssertNotNil(model.state)
            model.leaveSample()
            XCTAssertNil(model.state)
            XCTAssertNil(model.sample)
        }
        XCTAssertEqual(SampleData(folder: URL(fileURLWithPath: "/no/such")).samples, [])
    }

    func testAfterSampleDataTheDaemonIsToldWhatIsOnScreen() throws {
        var model = PopoverModel()
        _ = model.popover(isShown: true)
        _ = model.show(try Fixtures.state("state-main"), sample: "Main")
        model.leaveSample()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try Fixtures.state("state-main")))
        XCTAssertEqual(model.perform(.showHost("h1")), [.send(.showHost("h1"))])
    }

    func testSampleDataUsesItsOwnClock() throws {
        var model = PopoverModel()
        _ = model.show(try Fixtures.state("state-main"), sample: "Main")
        _ = model.perform(.showHost("h1"))
        XCTAssertEqual(model.hostDetail?.scanned?.text(now: model.now(Date())), "Scanned 8 s ago")
        XCTAssertEqual(model.perform(.send(.stop("t1"))), [])
        XCTAssertEqual(model.notice?.text, "This is sample data, so nothing was sent.")
    }
}
