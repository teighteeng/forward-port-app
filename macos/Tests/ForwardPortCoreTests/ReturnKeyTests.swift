import XCTest

@testable import ForwardPortCore

/// Return never opens a port to anyone and never trusts a server, whatever the screen.
final class ReturnKeyTests: XCTestCase {
    /// Every button and every form in a model of the app, however deep.
    private func collect(_ value: Any, _ choices: inout [Choice], _ forms: inout [PortForm]) {
        if let choice = value as? Choice { choices.append(choice) }
        if let form = value as? PortForm { forms.append(form) }
        for child in Mirror(reflecting: value).children {
            collect(child.value, &choices, &forms)
        }
    }

    /// The fixtures, and each of them with a stopped tunnel to anyone on every host, in every
    /// state of its connection.
    private func states() throws -> [(DaemonState, opens: Bool)] {
        let fixtures = try Fixtures.states()
        var all = fixtures.map { ($0.state, opens: false) }
        let shape = try XCTUnwrap(
            try Fixtures.state("state-main").tunnels.first { $0.id == "t6" })
        let connections: [Connection] =
            fixtures.flatMap { $0.state.hosts.map(\.connection) } + [
                .notConnected, .needsLogin, .dropped, .failed(.unreachable, sshText: []),
            ]
        for connection in connections {
            if case .connected = connection { continue }
            var state = try Fixtures.state("state-main")
            state.hosts[0].connection = connection
            var tunnel = shape
            (tunnel.hostId, tunnel.status) = (state.hosts[0].id, .stopped)
            tunnel.direction = .expose(askedFor: .anyone, whoCanConnect: .nobody)
            state.tunnels = [tunnel]
            all.append((state, opens: true))
        }
        return all
    }

    /// Every screen and window of one state.
    private func models(_ state: DaemonState) throws -> [Any] {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        var all: [Any] = [model.hostList as Any, model.addHost as Any]
        all += [TunnelList(state, host: nil) as Any]
        for step in [QuitStep.asking, .stopping, .failed(.noAnswer), .failed(.connectionLost)] {
            all.append(QuitWindow(step, state, isSample: false) as Any)
        }
        _ = model.openSettings()
        all.append(model.settingsWindow as Any)
        _ = model.perform(.addHost)
        all.append(model.addHostWindow as Any)
        for host in state.hosts {
            for side in [HostDetail.Side.server, .thisMac] {
                var input = HostDetail.Input()
                input.side = side
                all.append(HostDetail(host.id, in: state, clientId: "c1", input: input) as Any)
            }
            _ = model.perform(.showKeyChange(host.id))
            all.append(model.keyChangeWindow as Any)
        }
        return all
    }

    private func opensToAnyone(_ choice: Choice) -> Bool {
        ["Open to Anyone", "Open Anyway", "Trust and Connect"].contains(choice.title)
    }

    func testNoButtonThatOpensToAnyoneOrTrustsIsOnReturn() throws {
        var seen = Set<String>()
        func check(_ value: Any, connectOpens: Bool, _ what: String) {
            var choices: [Choice] = []
            var forms: [PortForm] = []
            collect(value, &choices, &forms)
            for choice in choices {
                seen.insert(choice.title)
                var connects = false
                switch choice.command {
                case .send(.connect), .tryLoginAgain: connects = true
                default: break
                }
                if opensToAnyone(choice) || (connectOpens && connects) {
                    XCTAssertFalse(choice.isDefault, "\(what): \(choice.title)")
                }
            }
            for form in forms where form.confirm == "Open to Anyone" || form.confirm == "Open Anyway"
            {
                seen.insert("form: " + form.confirm)
                XCTAssertFalse(form.confirmIsDefault, what)
            }
        }
        for (number, (state, opens)) in try states().enumerated() {
            // Only "h1" is the host of the tunnel that was added.
            for value in try models(state) {
                let isOfFirst =
                    (value as? HostDetail).map { $0.id == state.hosts.first?.id } ?? false
                check(value, connectOpens: opens && isOfFirst, "state \(number)")
            }
        }

        // The questions of a login, and the question that a reply brings.
        for name in try Fixtures.names() where name.hasPrefix("prompt-") {
            guard case .prompt(let prompt) = try Wire.read(try Fixtures.data(name)) else {
                continue
            }
            var model = PopoverModel()
            _ = model.handle(.link(.connected("c1")))
            _ = model.handle(.state(try Fixtures.state("state-main")))
            model.sent(.connect(prompt.hostId), id: prompt.actionId)
            _ = model.handle(.prompt(prompt))
            check(model.loginWindow(1) as Any, connectOpens: false, name)
        }
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try Fixtures.state("state-main")))
        _ = model.perform(.showHost("h1"))
        model.page.side = .thisMac
        for reason in [ClosedReason.wouldOpenToAnyone, .cannotTell(.noScan)] {
            model.page.form = nil
            model.sent(
                .expose("h1", localPort: 4000, serverPort: 4000, openTo: .serverOnly), id: "a1")
            _ = model.handle(.reply("a1", .failed(.closed(reason, tunnelId: nil), sshText: [])))
            check(model.hostDetail as Any, connectOpens: false, "\(reason)")
        }

        // A login that failed, where "Try Again" connects.
        guard case .prompt(let code) = try Wire.read(try Fixtures.data("prompt-code")) else {
            return XCTFail("no prompt")
        }
        model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try Fixtures.state("state-main")))
        model.sent(.connect(code.hostId), id: code.actionId)
        _ = model.handle(.prompt(code))
        _ = model.handle(
            .reply(code.actionId, .failed(.notConnected(.loginRefused), sshText: [])))
        check(model.loginWindow(1) as Any, connectOpens: false, "failed login")

        // Otherwise the test has looked at less than it says.
        for title in [
            "Connect", "Log In…", "Reconnect", "Try Again", "Open to Anyone", "Open Anyway",
            "Trust and Connect", "form: Open to Anyone", "form: Open Anyway",
        ] {
            XCTAssertTrue(seen.contains(title), "never seen: \(title)")
        }
    }

    func testConnectIsOnReturnOnlyWhenItOpensNothing() throws {
        for (state, opens) in try states() where state.hosts.first?.connection == .notConnected {
            let page = try XCTUnwrap(
                HostDetail(state.hosts[0].id, in: state, clientId: "c1"))
            guard case .message(let message) = page.body else { continue }
            XCTAssertEqual(message.choices.map(\.isDefault), [!opens])
        }
    }
}
