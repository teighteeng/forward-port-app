import Foundation
import XCTest

@testable import ForwardPortCore

/// The settings and Add Host windows, start at login, and checks after a wake.
final class SettingsTests: XCTestCase {
    private func connected(
        _ name: String = "state-main", loginItem: LoginItem = .on
    ) throws -> PopoverModel {
        var model = PopoverModel()
        model.loginItemIs(loginItem)
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try Fixtures.state(name)))
        return model
    }

    private func settings(
        _ name: String = "state-main", loginItem: LoginItem = .on
    ) throws -> PopoverModel {
        var model = try connected(name, loginItem: loginItem)
        XCTAssertEqual(
            model.perform(.openSettings), [.readLoginItem, .bringToFront(.settings)])
        XCTAssertEqual(model.windows, [.settings])
        return model
    }

    private let done = Outcome.done(tunnelId: nil, hostId: nil)
    private func refused(_ error: ActionError = .notPossible) -> Outcome {
        .failed(error, sshText: [])
    }

    // MARK: settings

    func testSettingsShowTheDaemonsValues() throws {
        var model = try settings()
        var daemon = try XCTUnwrap(model.settingsWindow?.daemon)
        XCTAssertEqual(daemon.scanEvery, 10)
        XCTAssertEqual(
            daemon.scanTimes.map(\.title),
            ["Every 5 seconds", "Every 10 seconds", "Every 30 seconds", "Every minute"])
        XCTAssertTrue(daemon.reconnect.isOn)
        XCTAssertEqual(daemon.hidden.map(\.name), ["code-forge", "old-forge"])
        // Changed in the terminal, to a value that is not in our list.
        var state = try Fixtures.state("state-main")
        state.settings = DaemonSettings(scanEverySeconds: 120, autoReconnect: false)
        _ = model.handle(.state(state))
        daemon = try XCTUnwrap(model.settingsWindow?.daemon)
        XCTAssertEqual(daemon.scanEvery, 120)
        XCTAssertEqual(daemon.scanTimes.last?.title, "Every 2 minutes")
        XCTAssertFalse(daemon.reconnect.isOn)
        // Without a daemon nothing old is shown.
        _ = model.handle(.link(.reconnecting(.lost)))
        XCTAssertEqual(model.windows, [.settings])
        XCTAssertNil(model.settingsWindow?.daemon)
        XCTAssertEqual(model.settingsWindow?.login.isEnabled, true)
    }

    func testAChangeThatFailsPutsTheDaemonsValueBack() throws {
        var model = try settings()
        let window = try XCTUnwrap(model.settingsWindow)
        let action = DaemonAction.changeSettings(scanEverySeconds: 30)
        XCTAssertEqual(model.perform(window.setScan(30)), [.send(action)])
        model.sent(action, id: "a1")
        XCTAssertEqual(model.settingsWindow?.daemon?.scanEvery, 30, "on its way")
        XCTAssertEqual(model.settingsWindow?.daemon?.canChangeScan, false)
        XCTAssertEqual(model.settingsWindow?.daemon?.reconnect.isEnabled, true)
        _ = model.handle(.reply("a1", refused()))
        XCTAssertEqual(model.settingsWindow?.daemon?.scanEvery, 10)
        XCTAssertEqual(model.settingsWindow?.daemon?.canChangeScan, true)
        XCTAssertEqual(
            model.settingsWindow?.problem?.text,
            "That setting cannot be changed right now, so it stays as it was.")
        XCTAssertNil(model.notice, "said once, where the user looks")

        // The next change takes the sentence away.
        let next = DaemonAction.changeSettings(autoReconnect: false)
        XCTAssertEqual(model.perform(window.setReconnect(false)), [.send(next)])
        XCTAssertNil(model.settingsWindow?.problem)
        model.sent(next, id: "a2")
        XCTAssertEqual(model.settingsWindow?.daemon?.reconnect.isOn, false)
        var state = try Fixtures.state("state-main")
        state.settings.autoReconnect = false
        _ = model.handle(.state(state))
        _ = model.handle(.reply("a2", done))
        XCTAssertEqual(model.settingsWindow?.daemon?.reconnect.isOn, false)
        XCTAssertNil(model.settingsWindow?.problem)

        // Never sent, lost on the way, and answered after the window has closed.
        XCTAssertEqual(model.perform(window.setScan(5)).count, 1)
        model.sent(.changeSettings(scanEverySeconds: 5), id: nil)
        XCTAssertEqual(model.settingsWindow?.problem, .connectionLost)
        XCTAssertEqual(model.perform(window.setScan(5)).count, 1)
        model.sent(.changeSettings(scanEverySeconds: 5), id: "a3")
        _ = model.handle(.link(.reconnecting(.lost)))
        XCTAssertEqual(model.settingsWindow?.problem, .connectionLost)
        XCTAssertNil(model.notice)
        model = try settings()
        _ = model.perform(window.setScan(5))
        model.sent(.changeSettings(scanEverySeconds: 5), id: "a4")
        _ = model.close(.settings)
        _ = model.handle(.reply("a4", refused(.cannotSave)))
        XCTAssertEqual(model.windows, [])
        XCTAssertNotNil(model.notice)
    }

    func testAHiddenHostIsShownAgain() throws {
        var model = try settings()
        let host = try XCTUnwrap(model.settingsWindow?.daemon?.hidden.first)
        let action = DaemonAction.hideHost("h10", hidden: false)
        XCTAssertEqual(host.show.label.plain, "Show code-forge in the list")
        XCTAssertEqual(model.perform(host.show.command), [.send(action)])
        model.sent(action, id: "a1")
        XCTAssertEqual(model.settingsWindow?.daemon?.hidden[0].show.isEnabled, false)
        XCTAssertEqual(model.perform(host.show.command), [], "a double click")
        for error in [ActionError.notPossible, .notFound] {
            _ = model.handle(.reply("a1", refused(error)))
            XCTAssertEqual(
                model.settingsWindow?.problem?.text.plain, "code-forge cannot be shown right now.")
            _ = model.perform(host.show.command)
            model.sent(action, id: "a1")
        }
        _ = model.handle(
            .state(try Fixtures.state("state-main").changing("h10") { $0.hidden = false }))
        _ = model.handle(.reply("a1", done))
        XCTAssertEqual(model.settingsWindow?.daemon?.hidden.map(\.name), ["old-forge"])

        // The same action from the popover is told there, also while the settings are open.
        let hide = DaemonAction.hideHost("h3", hidden: true)
        _ = model.perform(.send(hide))
        model.sent(hide, id: "a2")
        _ = model.handle(.reply("a2", refused()))
        XCTAssertEqual(model.notice?.text.plain, "birch-web-1 cannot be hidden right now.")
        XCTAssertNil(model.settingsWindow?.problem)
    }

    // MARK: start at login

    func testTheSettingsSayWhatMacOSSays() throws {
        var model = try settings(loginItem: .on)
        XCTAssertEqual(model.settingsWindow?.login.isOn, true)
        XCTAssertNil(model.settingsWindow?.loginWarning)
        // Turned off in System Settings.
        model.loginItemIs(.needsApproval)
        XCTAssertEqual(model.settingsWindow?.login.isOn, false)
        XCTAssertTrue(model.settingsWindow?.loginWarning?.contains("System Settings") == true)
        XCTAssertEqual(
            model.perform(try XCTUnwrap(model.settingsWindow?.loginChoice).command),
            [.openLoginSettings])
        model.loginItemIs(.off)
        XCTAssertEqual(
            model.settingsWindow?.loginWarning,
            "2 saved tunnels are set to start at login. With this off, they start when you "
                + "first open Forward Port after a restart.")
        _ = model.handle(.state(try Fixtures.state("state-no-tunnels")))
        XCTAssertNil(model.settingsWindow?.loginWarning)
    }

    func testTurningItOnAndOff() throws {
        for (wanted, item, error, fails) in [
            (true, .on, nil, false), (false, .off, nil, false),
            // Already as the user wants it.
            (true, .on, 12, false), (false, .off, 6, false),
            // The screen says what to do.
            (true, .needsApproval, 1, false),
            (true, .off, 3, true), (false, .on, 2, true), (true, .off, nil, true),
        ] as [(Bool, LoginItem, Int?, Bool)] {
            var model = try settings(loginItem: wanted ? .off : .on)
            XCTAssertEqual(model.perform(.openAtLogin(wanted)), [.changeLoginItem(wanted)])
            model.loginItemChanged(to: wanted, now: item, error: error)
            let problem = model.settingsWindow?.loginProblem?.text
            XCTAssertEqual(problem != nil, fails, "\(wanted) \(item)")
            XCTAssertEqual(problem?.contains("(error"), fails ? error != nil : nil)
            XCTAssertEqual(model.settingsWindow?.login.isOn, item == .on)
            XCTAssertNil(model.notice)
            // Read again when the window gets the keyboard: the sentence stays while it is true.
            model.loginItemIs(item)
            XCTAssertEqual(model.settingsWindow?.loginProblem?.text, problem)
            if fails {
                model.loginItemIs(wanted ? .on : .off)
                XCTAssertNil(model.settingsWindow?.loginProblem)
            }
        }
    }

    /// Never a silent "starts at login" that does not happen, and never turned on by itself.
    func testATunnelThatWillNotStartAtLoginSaysSo() throws {
        var model = try connected(loginItem: .off)
        _ = model.popover(isShown: true)
        _ = model.perform(.showTunnels(nil))
        var hint = try XCTUnwrap(model.tunnelList?.loginHint)
        XCTAssertEqual(
            hint.text,
            "2 tunnels here are set to start at login. Forward Port does not open at login, so "
                + "they start when you first open it after a restart.")
        XCTAssertEqual(
            model.tunnelList?.sections[0].rows[0].flags,
            "Starts when Forward Port first opens, reconnects")
        model.tunnelFilter = "no such tunnel"
        XCTAssertNil(model.tunnelList?.loginHint)

        _ = model.perform(.showHost("h1"))
        hint = try XCTUnwrap(model.hostDetail?.tunnels?.loginHint)
        XCTAssertTrue(
            hint.text.hasPrefix("1 tunnel here is set to start at login. Forward Port does not"))
        // Turning on the tunnel's own setting asks macOS for nothing.
        let action = DaemonAction.changeTunnel("t4", startAtLogin: true)
        XCTAssertEqual(model.perform(.send(action)), [.send(action)])

        XCTAssertEqual(hint.choice?.command, .openAtLogin(true))
        XCTAssertEqual(model.perform(.openAtLogin(true)), [.changeLoginItem(true)])
        model.loginItemChanged(to: true, now: .off, error: 1)
        XCTAssertTrue(model.notice?.text.contains("(error 1)") == true, "no window to say it in")
        model.loginItemChanged(to: true, now: .needsApproval, error: 1)
        XCTAssertEqual(model.hostDetail?.tunnels?.loginHint?.choice?.command, .openLoginSettings)
        model.loginItemChanged(to: true, now: .on, error: nil)
        XCTAssertNil(model.hostDetail?.tunnels?.loginHint)
        _ = model.perform(.showTunnels(nil))
        XCTAssertEqual(
            model.tunnelList?.sections[0].rows[0].flags, "Starts at login, reconnects")
    }

    // MARK: add host

    private func adding() throws -> (PopoverModel, NewHost) {
        var model = try connected()
        XCTAssertEqual(model.addHost, HostList.addHost)
        XCTAssertEqual(model.perform(HostList.addHost.command), [.bringToFront(.addHost)])
        model.newHost.name = " spruce-api "
        model.newHost.address = "203.0.113.24"
        model.newHost.user = "deploy"
        model.keyFileChosen("/Users/me/.ssh/id_work")
        model.newHost.jumpHost = "edge-gate"
        return (
            model,
            NewHost(
                name: "spruce-api", address: "203.0.113.24", port: 22, user: "deploy",
                keyFile: "/Users/me/.ssh/id_work", jumpHost: "edge-gate")
        )
    }

    func testTheAddHostWindowClosesOnlyWhenItIsDone() throws {
        var (model, host) = try adding()
        XCTAssertEqual(
            model.addHostWindow?.jumpHosts.map(\.title).prefix(3),
            ["None", "atlas-staging", "pine-metrics"])
        XCTAssertEqual(model.perform(.sendNewHost), [.send(.addHost(host))])
        model.sent(.addHost(host), id: "a1")
        XCTAssertEqual(model.addHostWindow?.isWaiting, true)
        XCTAssertEqual(model.addHostWindow?.choices.map(\.isEnabled), [true, false])
        XCTAssertEqual(model.perform(.sendNewHost), [], "a double click")
        XCTAssertEqual(model.handle(.state(try Fixtures.state("state-host-added"))), [])
        XCTAssertEqual(model.windows, [.addHost])
        let reply = DaemonClient.Event.reply("a1", .done(tunnelId: nil, hostId: "h12"))
        XCTAssertEqual(model.handle(reply), [], "it does not connect")
        XCTAssertEqual(model.windows, [])
        XCTAssertEqual(model.screen, .hosts)
        XCTAssertNil(model.notice)
        // The next one starts empty.
        _ = model.perform(.addHost)
        XCTAssertEqual(model.newHost, NewHostInput())
    }

    func testEverythingTypedStaysAfterAFailure() throws {
        for field in [HostField.name, .address, .port, .user, .keyFile, .jumpHost] {
            var (model, host) = try adding()
            let typed = model.newHost
            _ = model.perform(.sendNewHost)
            model.sent(.addHost(host), id: "a1")
            _ = model.handle(.reply("a1", refused(.invalidValue(field, .notAllowed))))
            let window = try XCTUnwrap(model.addHostWindow)
            XCTAssertNotNil(window.problem(field), "\(field)")
            XCTAssertNil(window.problem)
            for other in [HostField.name, .address, .port, .user, .keyFile, .jumpHost]
            where other != field {
                XCTAssertNil(window.problem(other))
            }
            XCTAssertFalse(window.isWaiting)
            XCTAssertNil(model.notice)
            model.newHost.name += ""  // Return writes the same text again
            XCTAssertNotNil(model.addHostWindow?.problem(field))
            model.newHost.problem = nil
            XCTAssertEqual(model.newHost, typed)
            XCTAssertEqual(model.perform(.sendNewHost), [.send(.addHost(host))])
        }
    }

    func testOtherFailuresAreAboveTheButtons() throws {
        for (outcome, words) in [
            (refused(), "The host cannot be added right now."),
            (refused(.cannotSave), "cannot write to its folder"),
            (refused(.needsLogin), "That did not work."),
            (refused(.invalidValue(.scanEverySeconds, .notAllowed)), "time between scans"),
            (nil, "connection"),
        ] as [(Outcome?, String)] {
            var (model, host) = try adding()
            _ = model.perform(.sendNewHost)
            model.sent(.addHost(host), id: outcome == nil ? nil : "a1")
            if let outcome { _ = model.handle(.reply("a1", outcome)) }
            XCTAssertTrue(model.addHostWindow?.problem?.text.contains(words) == true, words)
            XCTAssertEqual(model.newHost.address, "203.0.113.24")
            XCTAssertNil(model.notice)
        }
        // Lost on the way.
        var (model, host) = try adding()
        _ = model.perform(.sendNewHost)
        model.sent(.addHost(host), id: "a1")
        _ = model.handle(.link(.reconnecting(.lost)))
        XCTAssertEqual(model.addHostWindow?.problem, .connectionLost)
        XCTAssertEqual(
            model.addHostWindow?.jumpHosts.map(\.title), ["None", "edge-gate"], "still picked")
        XCTAssertNil(model.addHost)
    }

    func testAWrongPortIsNotSent() throws {
        var (model, _) = try adding()
        for port in ["", "ssh", "0", "70000"] {
            model.newHost.port = port
            XCTAssertEqual(model.perform(.sendNewHost), [])
            XCTAssertEqual(model.addHostWindow?.problem(.port), PortForm.wrongPort)
        }
        model.newHost.port = "2222"
        XCTAssertNil(model.addHostWindow?.problem(.port))
        XCTAssertEqual(model.perform(.sendNewHost).count, 1)
    }

    /// A reply to a window that was closed says nothing about the one that is open now.
    func testALateReplyLeavesTheNextWindowAlone() throws {
        for outcome in [done, refused()] {
            var (model, host) = try adding()
            _ = model.perform(.sendNewHost)
            model.sent(.addHost(host), id: "a1")
            _ = model.close(.addHost)
            _ = model.perform(.addHost)
            model.newHost.name = "other"
            _ = model.handle(.reply("a1", outcome))
            XCTAssertEqual(model.windows, [.addHost])
            XCTAssertEqual(model.newHost.name, "other")
            XCTAssertNil(model.addHostWindow?.problem)
            XCTAssertEqual(model.notice != nil, outcome != done)
        }
        var (model, _) = try adding()
        _ = model.close(.addHost)
        model.keyFileChosen("/x")
        XCTAssertEqual(model.windows, [])
        XCTAssertEqual(model.perform(.chooseKeyFile), [])
        XCTAssertEqual(model.perform(.sendNewHost), [])
    }

    // MARK: wake and network

    private func timer(_ effects: [PopoverModel.Effect]) throws -> (Int, Double) {
        guard case .startCheckTimer(let number, let seconds) = effects.first else {
            throw CocoaError(.featureUnsupported)
        }
        return (number, seconds)
    }

    func testAWakeAndTheNetworkAfterItAreOneMessage() throws {
        var model = try connected()
        XCTAssertEqual(model.networkChanged(at: 0), [], "the first one only says what is there")
        let first = try timer(model.wokeUp(at: 100))
        XCTAssertEqual(first.1, 5)
        let second = try timer(model.networkChanged(at: 104))
        XCTAssertEqual(second.1, 2)
        XCTAssertEqual(model.checkTimeIsUp(first.0), [])
        XCTAssertEqual(
            model.checkTimeIsUp(second.0), [.send(.checkConnections(.wokeUp))])
        XCTAssertEqual(model.checkTimeIsUp(second.0), [], "once")

        // The other way round.
        _ = model.networkChanged(at: 200)
        let wake = try timer(model.wokeUp(at: 201))
        XCTAssertEqual(model.checkTimeIsUp(wake.0), [.send(.checkConnections(.wokeUp))])
        let alone = try timer(model.networkChanged(at: 300))
        XCTAssertEqual(alone.1, 2)
        XCTAssertEqual(
            model.checkTimeIsUp(alone.0), [.send(.checkConnections(.networkChanged))])
    }

    func testANetworkThatKeepsChangingIsToldInTheEnd() throws {
        var model = try connected()
        _ = model.networkChanged(at: 0)
        var last = 0
        for time in stride(from: 100.0, through: 109.0, by: 1.0) {
            let (number, seconds) = try timer(model.networkChanged(at: time))
            XCTAssertLessThanOrEqual(time + seconds, 110)
            last = number
        }
        XCTAssertEqual(
            model.checkTimeIsUp(last), [.send(.checkConnections(.networkChanged))])
    }

    /// Nobody asked for these, so a failure is not for the user.
    func testWhatTheAppSendsByItselfNeverCausesANotice() throws {
        for action in [
            DaemonAction.checkConnections(.wokeUp), .checkConnections(.networkChanged),
            .showHost("h1"), .showHost(nil),
        ] {
            var model = try connected()
            model.sent(action, id: nil)
            XCTAssertNil(model.notice)
            model.sent(action, id: "a1")
            _ = model.handle(.reply("a1", refused()))
            XCTAssertNil(model.notice)
            model.sent(action, id: "a2")
            _ = model.handle(.link(.reconnecting(.lost)))
            XCTAssertNil(model.notice)
        }
    }

    func testNoCheckWithoutADaemonOrWithSampleData() throws {
        var model = PopoverModel()
        _ = model.networkChanged(at: 0)
        XCTAssertEqual(model.checkTimeIsUp(try timer(model.wokeUp(at: 1)).0), [])
        _ = model.show(try Fixtures.state("state-main"), sample: "Main")
        XCTAssertEqual(model.checkTimeIsUp(try timer(model.wokeUp(at: 100)).0), [])
        // The first report came before the samples and never comes again.
        model.leaveSample()
        _ = model.handle(.state(try Fixtures.state("state-main")))
        let number = try timer(model.networkChanged(at: 200)).0
        XCTAssertEqual(
            model.checkTimeIsUp(number), [.send(.checkConnections(.networkChanged))])
    }

    // MARK: sample data

    func testTheWindowsInSampleDataDoNothing() throws {
        let data = SampleData(folder: Fixtures.folder)
        let samples = data.windows.filter { data.window(of: $0) != nil }
        XCTAssertEqual(samples.count, 4)
        for sample in samples {
            var model = PopoverModel()
            _ = model.show(
                try XCTUnwrap(data.state(of: sample)), sample: sample.title,
                prompt: data.prompt(of: sample), window: data.window(of: sample))
            model.loginItemIs(.on)
            if let window = model.settingsWindow {
                XCTAssertEqual(window.login.isOn, false, "not what this Mac says")
                XCTAssertNotNil(window.loginWarning)
                XCTAssertEqual(model.perform(.openAtLogin(true)), [])
                XCTAssertEqual(model.settingsWindow?.loginProblem, .sampleOnly)
                XCTAssertEqual(model.perform(window.setScan(5)), [])
                XCTAssertEqual(model.settingsWindow?.problem, .sampleOnly)
            } else {
                XCTAssertNotNil(model.addHostWindow)
                XCTAssertEqual(
                    model.addHostWindow?.problem(.name) != nil,
                    sample.title == "Add host name taken")
                XCTAssertEqual(model.perform(.sendNewHost), [])
                XCTAssertEqual(model.addHostWindow?.problem, .sampleOnly)
            }
            XCTAssertEqual(model.windows.count, 1)
            model.leaveSample()
            XCTAssertEqual(model.windows, [])
            XCTAssertNil(model.loginItem)
        }
    }
}
