import Foundation
import XCTest

@testable import ForwardPortCore

final class WindowTests: XCTestCase {
    private func connected(_ name: String = "state-main") throws -> PopoverModel {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(try Fixtures.state(name)))
        return model
    }

    private func prompt(_ name: String, id: PromptId = "p1", action: ActionId = "a1") throws
        -> Prompt
    {
        guard case .prompt(var prompt) = try Wire.read(Fixtures.data(name)) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        prompt.id = id
        prompt.actionId = action
        return prompt
    }

    /// A model with one login window open.
    private func asked(_ name: String) throws -> (PopoverModel, LoginWindow) {
        var model = try connected()
        model.sent(.connect("h1"), id: "a1")
        XCTAssertEqual(model.handle(.prompt(try prompt(name))), [.startPause(1)])
        model.pauseIsOver(1)
        let id = try XCTUnwrap(loginIds(model).first)
        return (model, try XCTUnwrap(model.loginWindow(id)))
    }

    private func loginIds(_ model: PopoverModel) -> [Int] {
        model.windows.compactMap { if case .login(let id) = $0 { id } else { nil } }.sorted()
    }

    private let done = Outcome.done(tunnelId: nil, hostId: nil)

    func testDrawWindows() throws {
        guard ProcessInfo.processInfo.environment["FWD_DRAW_WINDOWS"] != nil else {
            throw XCTSkip("only to read the windows")
        }
        for name in try Fixtures.names().filter({ $0.hasPrefix("prompt-") }) {
            print("=====", name)
            print(Drawing.text(try asked(name).1).joined(separator: "\n"))
        }
        for (name, host) in [
            ("state-host-key-changed", "h1"), ("state-host-key-changed-port", "h6"),
        ] as [(String, HostId)] {
            var model = try connected(name)
            _ = model.perform(.showKeyChange(host))
            print("=====", name)
            print(Drawing.text(try XCTUnwrap(model.keyChangeWindow)).joined(separator: "\n"))
        }
        for name in [
            "state-main", "state-open-to-anyone", "state-worst", "state-expose-not-confirmed",
        ] {
            var model = try connected(name)
            _ = model.quit()
            print("===== quit", name)
            print(Drawing.text(try XCTUnwrap(model.quitWindow)).joined(separator: "\n"))
        }
        let data = SampleData(folder: Fixtures.folder)
        for sample in data.windows {
            guard let window = data.window(of: sample) else { continue }
            var model = PopoverModel()
            _ = model.show(
                try XCTUnwrap(data.state(of: sample)), sample: sample.title, window: window)
            print("=====", sample.title)
            if let settings = model.settingsWindow {
                print(Drawing.text(settings).joined(separator: "\n"))
            }
            if let add = model.addHostWindow {
                print(Drawing.text(add, model.newHost).joined(separator: "\n"))
            }
        }
    }

    func testAllWordsAreFitToRead() throws {
        var texts: [[String]] = []
        for name in try Fixtures.names().filter({ $0.hasPrefix("prompt-") }) {
            texts.append(Drawing.text(try asked(name).1))
        }
        for (name, state) in try Fixtures.states() {
            for step in [
                QuitStep.asking, .stopping, .failed(.noAnswer), .failed(.connectionLost),
                .failed(.stillActive), .failed(.refused(nil)), .failed(.refused(.sampleOnly)),
            ] {
                for state in [state, nil] {
                    let window = QuitWindow(step, state, isSample: false)
                    texts.append([name] + Drawing.text(window))
                    XCTAssertLessThanOrEqual(window.choices.filter(\.isDefault).count, 1)
                }
            }
        }
        for (_, state) in try Fixtures.states() {
            for state in [state, nil] {
                for item in [LoginItem.on, .off, .needsApproval, nil] {
                    let step = SettingsStep(
                        problem: .sampleOnly, loginProblem: LoginItem.failed(true, code: 1))
                    texts.append(
                        Drawing.text(
                            SettingsWindow(state, loginItem: item, step: step, pending: [])))
                    if let hint = state.flatMap({ item?.hint($0.tunnels) }) {
                        texts.append([hint.text])
                    }
                }
                let input = NewHostInput()
                texts.append(Drawing.text(AddHostWindow(input, state), input))
            }
        }
        for text in texts.map({ $0.joined(separator: "\n") }) {
            for bad in ["nil", "Optional", "\u{2014}", "()", "1 tunnels", " .", "1 active tunnels"]
            {
                XCTAssertFalse(text.contains(bad), "\(bad) in \(text)")
            }
        }
    }

    // MARK: login

    func testOnlySshsOwnQuestionGetsThePassphraseWindow() throws {
        let (_, key) = try asked("prompt-key-passphrase")
        XCTAssertEqual(key.title.plain, "Unlock your key for deploy@atlas-staging")
        XCTAssertNil(key.quote)
        XCTAssertEqual(key.field, "Passphrase")
        XCTAssertEqual(key.send, "Unlock")

        // The same question, but written by the server.
        let (_, fake) = try asked("prompt-server-imitates")
        XCTAssertEqual(fake.title.plain, "Log in to deploy@atlas-staging")
        XCTAssertEqual(
            fake.quote?.lines, ["Enter passphrase for key '/home/deploy/.ssh/id_ed25519':"])
        XCTAssertEqual(fake.field, "Your answer")
        XCTAssertFalse(fake.text.contains("passphrase"))
    }

    /// Whatever the server writes, also nothing at all.
    func testTheServersTextIsAlwaysAQuoteWithTheWarning() throws {
        for lines in [
            [], ["Password:"], ["Unlock your key for deploy@atlas-staging", "Passphrase"],
            Array(repeating: String(repeating: "x", count: 300), count: 40),
        ] {
            var model = try connected()
            var question = try prompt("prompt-code")
            question.question = .serverSays(lines)
            _ = model.handle(.prompt(question))
            XCTAssertEqual(model.loginWindow(1)?.canSend(isEmpty: true), false)
            XCTAssertEqual(model.loginWindow(1)?.canSend(isEmpty: false), true)
            XCTAssertEqual(model.answer(1, Secret("")), [], "too soon")
            model.pauseIsOver(1)
            let window = try XCTUnwrap(model.loginWindow(1))
            XCTAssertEqual(window.quote?.lines, lines.isEmpty ? ["(no text)"] : lines)
            XCTAssertEqual(window.quote?.isLong, lines.count == 40)
            XCTAssertEqual(window.quote?.title, "The server says:")
            XCTAssertEqual(
                window.warning?.plain,
                "This question comes from atlas-staging, so never answer with the passphrase of a "
                    + "key.")
            XCTAssertTrue(window.canSend(isEmpty: true), "an empty answer can be right")
        }
    }

    func testSshsPasswordQuestionNamesTheServerItGoesTo() throws {
        let (_, window) = try asked("prompt-jump-host-password")
        XCTAssertEqual(window.title.plain, "Password for jump@edge-gate")
        XCTAssertEqual(
            window.text.plain,
            "edge-gate asks for the password of jump. This login is needed on the way to "
                + "maple-db.")
        XCTAssertTrue(window.warning?.plain.contains("goes to edge-gate") == true)
        XCTAssertNil(window.quote)
        XCTAssertFalse(window.canSend(isEmpty: true))
        XCTAssertTrue(window.canSend(isEmpty: false))
    }

    func testANewHostKeyIsNeverTrustedByReturn() throws {
        var (model, window) = try asked("prompt-new-host-key")
        XCTAssertEqual(window.title.plain, "First connection to deploy@atlas-staging")
        XCTAssertNil(window.field)
        XCTAssertNil(window.send)
        XCTAssertEqual(window.choices.map(\.title), ["Trust and Connect", "Cancel"])
        XCTAssertEqual(window.choices.map(\.isDefault), [false, true])
        XCTAssertEqual(
            window.fingerprint?.value, "SHA256:q7VxN2mPzR4tYb8KcLw0HsJd5fGa1eUo9iXn3vTyMkE")
        XCTAssertEqual(model.answer(1, Secret("yes")), [], "text does not fit this question")
        XCTAssertEqual(model.perform(.trustHostKey(1)), [.answer("p1", .trustHostKey)])
        XCTAssertEqual(model.perform(.trustHostKey(1)), [], "a double click")

        (model, _) = try asked("prompt-code")
        XCTAssertEqual(model.perform(.trustHostKey(1)), [], "no key to trust")
    }

    /// The conversation of the fixture, from the first question to the reply.
    func testTheWindowStaysUntilTheReply() throws {
        var model = PopoverModel()
        var seen: [String] = []
        for step in try Fixtures.steps("flow-login-wrong-password")
        where step.from == "daemon" && step.to == "tui" {
            switch try step.daemonMessage() {
            case .welcome(let welcome): _ = model.handle(.link(.connected(welcome.clientId)))
            case .state(let state): _ = model.handle(.state(state))
            case .reply(let id, let outcome):
                _ = model.handle(.reply(id, outcome))
                if id == "a1" { seen.append("reply \(model.windows.count)") }
            case .prompt(let prompt):
                XCTAssertEqual(model.handle(.prompt(prompt)), [.startPause(seen.count + 1)])
                XCTAssertEqual(model.windows, [.login(1)], "the same window")
                let window = try XCTUnwrap(model.loginWindow(1))
                XCTAssertFalse(window.isWaiting)
                seen.append("\(window.question) \(window.problem ?? "-")")
                XCTAssertEqual(
                    model.answer(1, Secret("x")), [.answer(prompt.id, .text(Secret("x")))])
                XCTAssertEqual(model.answer(1, Secret("x")), [], "one answer for each question")
                XCTAssertEqual(model.loginWindow(1)?.isWaiting, true)
                XCTAssertEqual(model.loginWindow(1)?.canSend(isEmpty: false), false)
            case .closing: XCTFail("closing")
            }
        }
        XCTAssertEqual(
            seen, ["1 -", "2 The server did not accept that. Try again.", "reply 0"])
        XCTAssertNil(model.notice)
    }

    func testClosingTheWindowCancels() throws {
        for command in [nil, Command.close(.login(1))] {
            var (model, _) = try asked("prompt-code")
            let effects = command.map { model.perform($0) } ?? model.close(.login(1))
            XCTAssertEqual(effects, [.answer("p1", .cancel)])
            XCTAssertEqual(model.windows, [])
            XCTAssertEqual(model.close(.login(1)), [], "only once")
            let reply = DaemonClient.Event.reply("a1", .failed(.loginCancelled(), sshText: []))
            _ = model.handle(reply)
            XCTAssertNil(model.notice, "the user did it")
            XCTAssertEqual(model.closedLogins, [])
        }
    }

    /// The daemon ignores a cancel to a question that is answered, so the next one gets it.
    func testClosingAfterTheAnswerCancelsAtTheNextQuestion() throws {
        var (model, _) = try asked("prompt-code")
        _ = model.answer(1, Secret("1"))
        XCTAssertEqual(model.close(.login(1)), [])
        let next = try prompt("prompt-password-again", id: "p2")
        XCTAssertEqual(model.handle(.prompt(next)), [.answer("p2", .cancel)])
        XCTAssertEqual(model.windows, [])
        // Another login of the same host asks again.
        let other = try prompt("prompt-code", id: "p3", action: "a2")
        XCTAssertEqual(model.handle(.prompt(other)), [.startPause(2)])
        XCTAssertEqual(model.windows, [.login(2)])
    }

    func testOneWindowForEachLogin() throws {
        var (model, _) = try asked("prompt-code")
        _ = model.handle(.prompt(try prompt("prompt-jump-host-password", id: "p2", action: "a2")))
        XCTAssertEqual(model.windows, [.login(1), .login(2)])
        XCTAssertEqual(model.answer(2, Secret("x")), [.answer("p2", .text(Secret("x")))])
        _ = model.handle(.reply("a2", done))
        XCTAssertEqual(model.windows, [.login(1)])
    }

    func testAWindowWithAFieldKeepsTheKeyboard() throws {
        for name in try Fixtures.names().filter({ $0.hasPrefix("prompt-") }) {
            let (model, window) = try asked(name)
            XCTAssertEqual(model.givesUpKeyboard(.login(1)), window.field == nil, name)
        }
        let model = try connected()
        XCTAssertTrue(model.givesUpKeyboard(.keyChange))
        XCTAssertTrue(model.givesUpKeyboard(.quit))
        XCTAssertTrue(model.givesUpKeyboard(.settings))
        XCTAssertFalse(model.givesUpKeyboard(.addHost))
    }

    /// The first Return sends login A, whose window closes, and B's gets the keyboard. The second
    /// one must not send what is in B's field.
    func testALateReturnNeverSendsTheNextWindow() throws {
        for name in ["prompt-code", "prompt-password-again"] {
            var (model, _) = try asked(name)
            _ = model.handle(.prompt(try prompt("prompt-code", id: "p2", action: "a2")))
            model.pauseIsOver(2)
            XCTAssertEqual(model.answer(2, Secret("x")), [.answer("p2", .text(Secret("x")))])
            _ = model.handle(.reply("a2", done))
            let question = model.loginWindow(1)?.question
            XCTAssertEqual(model.windowGotKeyboard(.login(1)), [.startPause(3)])
            XCTAssertEqual(
                model.loginWindow(1)?.question, question, "the same view, so the text stays")
            for typed in [Secret(""), Secret("half a pass")] {
                XCTAssertFalse(model.canAnswer(1, typed))
                XCTAssertEqual(model.answer(1, typed), [])
            }
            // And again, before the pause is over: the first timer has no say any more.
            XCTAssertEqual(model.windowGotKeyboard(.login(1)), [.startPause(4)])
            model.pauseIsOver(3)
            XCTAssertFalse(model.canAnswer(1, Secret("x")))
            model.pauseIsOver(4)
            XCTAssertEqual(model.answer(1, Secret("x")), [.answer("p1", .text(Secret("x")))])
            XCTAssertEqual(model.windowGotKeyboard(.login(1)), [], "it waits for the reply")
        }
    }

    /// The window gets the keyboard as it opens: a password that is pasted at once goes.
    func testANewWindowTakesAnAnswerAtOnce() throws {
        var model = try connected()
        _ = model.handle(.prompt(try prompt("prompt-code")))
        XCTAssertEqual(model.windowGotKeyboard(.login(1)), [.startPause(2)])
        model.pauseIsOver(1)
        XCTAssertFalse(model.canAnswer(1, Secret("")), "a whole second from now on")
        XCTAssertTrue(model.canAnswer(1, Secret("x")))
        XCTAssertEqual(model.windowGotKeyboard(.quit), [])
        XCTAssertEqual(model.windowGotKeyboard(.login(9)), [])
    }

    func testAFailedLoginIsNotClosedByALateReturn() throws {
        var (model, _) = try failedWindow(.notConnected, .other)
        model.pauseIsOver(2)
        XCTAssertEqual(model.windowGotKeyboard(.login(1)), [.startPause(3)])
        XCTAssertEqual(model.loginWindow(1)?.choices.map(\.isEnabled), [false, false])
        model.pauseIsOver(3)
        XCTAssertEqual(model.loginWindow(1)?.choices.map(\.isEnabled), [true, true])
    }

    // MARK: a login that failed

    private func failedWindow(
        _ connection: Connection, _ error: ActionError, _ text: [String] = []
    ) throws -> (PopoverModel, LoginWindow) {
        var (model, _) = try asked("prompt-code")
        let state = try Fixtures.state("state-main").changing("h1") { $0.connection = connection }
        _ = model.handle(.state(state))
        XCTAssertEqual(
            model.handle(.reply("a1", .failed(error, sshText: text))), [.startPause(2)])
        XCTAssertEqual(model.windows, [.login(1)], "the same window")
        return (model, try XCTUnwrap(model.loginWindow(1)))
    }

    /// If it closed by itself, the rest of a password would go to the next window.
    func testAFailedLoginKeepsItsWindowAndSaysWhy() throws {
        let text = (1...9).map { "line \($0)" }
        for reason in [
            ConnectFailure.unreachable, .portClosed, .nameNotFound, .loginRefused, .other,
        ] {
            var (model, window) = try failedWindow(
                .failed(reason, sshText: text), .notConnected(reason), text)
            _ = model.perform(.showHost("h1"))
            guard case .message(let message) = model.hostDetail?.body else {
                return XCTFail("\(reason)")
            }
            XCTAssertEqual(window.title, message.title)
            XCTAssertEqual(window.text, message.text)
            XCTAssertEqual(window.quote?.title, "ssh says:")
            XCTAssertEqual(window.quote?.lines, text)
            XCTAssertEqual(window.quote?.isLong, true)
            XCTAssertTrue(window.isFailed)
            XCTAssertNil(window.field)
            XCTAssertNil(window.send)
            XCTAssertTrue(model.givesUpKeyboard(.login(1)))
            XCTAssertEqual(model.answer(1, Secret("rest of a password")), [])
            XCTAssertEqual(window.choices.map(\.title), ["Try Again", "Close"])
            XCTAssertEqual(window.choices.map(\.isDefault), [false, true])
            XCTAssertEqual(
                window.choices.map(\.isEnabled), [false, false], "Return may still be on its way")
            model.pauseIsOver(1)
            XCTAssertEqual(
                model.loginWindow(1)?.choices[1].isEnabled, false, "that was another question")
            model.pauseIsOver(2)
            window = try XCTUnwrap(model.loginWindow(1))
            XCTAssertEqual(window.choices.map(\.isEnabled), [true, true])
            XCTAssertEqual(model.perform(.close(.login(1))), [], "nothing left to cancel")
            XCTAssertEqual(model.windows, [])
            XCTAssertEqual(model.closedLogins, [])
        }
    }

    func testTryAgainAfterAFailedLogin() throws {
        var (model, _) = try failedWindow(
            .failed(.loginRefused, sshText: []), .notConnected(.loginRefused))
        XCTAssertNil(model.loginWindow(1)?.quote)
        XCTAssertEqual(model.perform(.tryLoginAgain(1)), [.send(.connect("h1"))])
        XCTAssertEqual(model.windows, [])
        XCTAssertEqual(model.perform(.tryLoginAgain(1)), [], "a double click")

        // What the user wanted was a tunnel, so that is what is tried again.
        model = try connected()
        model.sent(.start("t4"), id: "a1")
        _ = model.handle(.prompt(try prompt("prompt-code")))
        _ = model.handle(.reply("a1", .failed(.notConnected(.loginRefused), sshText: [])))
        XCTAssertEqual(model.perform(.tryLoginAgain(1)), [.send(.start("t4"))])

        // Tried again in the popover: one window for the host, and none when it works.
        for ends in [true, false] {
            (model, _) = try failedWindow(
                .failed(.loginRefused, sshText: []), .notConnected(.loginRefused))
            _ = model.perform(.showHost("h1"))
            model.sent(.connect("h1"), id: "a2")
            if ends {
                _ = model.handle(.reply("a2", done))
                XCTAssertEqual(model.windows, [])
            } else {
                _ = model.handle(.prompt(try prompt("prompt-code", id: "p2", action: "a2")))
                XCTAssertEqual(model.windows, [.login(2)])
            }
        }
    }

    func testShowWindowIsNotForAFailedLogin() throws {
        var (model, _) = try failedWindow(
            .loggingIn(clientId: "c1", client: .menuBar), .notConnected(.loginRefused))
        XCTAssertEqual(model.perform(.showLogin("h1")), [])
        XCTAssertFalse(model.hasLogin("h1"))
    }

    func testALoginThatEndsWithAChangedKeyShowsTheDetails() throws {
        let changed = try XCTUnwrap(Fixtures.state("state-host-key-changed").host("h1"))
        var (model, window) = try failedWindow(
            changed.connection, .notConnected(.hostKeyChanged), ["x"])
        XCTAssertEqual(window.title.plain, "The host key of atlas-staging changed")
        XCTAssertEqual(window.choices.map(\.title), ["Show Details…", "Close"])
        XCTAssertEqual(window.choices.map(\.isDefault), [false, true])
        XCTAssertEqual(model.perform(window.choices[0].command), [.bringToFront(.keyChange)])
        XCTAssertEqual(model.windows, [.keyChange], "one takes the place of the other")

        // The state has no word of the change, so there are no details to show.
        (_, window) = try failedWindow(.notConnected, .notConnected(.hostKeyChanged))
        XCTAssertEqual(window.choices.map(\.title), ["Try Again", "Close"])
    }

    /// Everything else that can end an action: the window always has a reason.
    func testEveryOtherErrorHasAReasonInTheWindow() throws {
        for (error, title, words) in [
            (ActionError.other, "Cannot connect to atlas-staging", "ssh ended before"),
            (.needsLogin, "Cannot connect to atlas-staging", "ssh ended before"),
            (.cannotSave, "That did not work", "cannot write to its folder"),
            (.notFound, "That did not work", "no longer in the list"),
            (.refused(.serverSaidNo, tunnelId: "t1"), "That did not work", "refused port 5432"),
            (.refused(.serverSaidNo, tunnelId: "gone"), "That did not work", "shows more about"),
        ] as [(ActionError, String, String)] {
            let (_, window) = try failedWindow(.notConnected, error)
            XCTAssertEqual(window.title.plain, title)
            XCTAssertTrue(window.text.contains(words), window.text)
        }
        // The login has worked, so nothing may say that it has not.
        let (_, window) = try failedWindow(.connected(responseMs: 1), .other, ["x"])
        XCTAssertEqual(window.title, "That did not work")
        XCTAssertEqual(window.text.plain, "The menu bar window shows more about atlas-staging.")
        // Nobody to ask again.
        var (model, _) = try failedWindow(.notConnected, .other)
        _ = model.handle(.link(.reconnecting(.lost)))
        XCTAssertEqual(model.windows, [])
    }

    /// With a jump host two new keys can follow each other, and the buttons do not move.
    func testADoubleClickNeverTrustsASecondKey() throws {
        var (model, _) = try asked("prompt-new-host-key")
        XCTAssertEqual(model.perform(.trustHostKey(1)), [.answer("p1", .trustHostKey)])
        let second = try prompt("prompt-new-host-key", id: "p2")
        XCTAssertEqual(model.handle(.prompt(second)), [.startPause(2)])
        XCTAssertEqual(model.loginWindow(1)?.choices.map(\.isEnabled), [false, true])
        XCTAssertEqual(model.perform(.trustHostKey(1)), [])
        model.pauseIsOver(1)
        XCTAssertEqual(model.perform(.trustHostKey(1)), [], "the timer of the first question")
        model.pauseIsOver(2)
        XCTAssertEqual(model.loginWindow(1)?.choices.map(\.isEnabled), [true, true])
        XCTAssertEqual(model.perform(.trustHostKey(1)), [.answer("p2", .trustHostKey)])
    }

    func testADoubleReturnNeverSendsAnEmptyAnswer() throws {
        var (model, _) = try asked("prompt-password-again")
        XCTAssertEqual(model.answer(1, Secret("x")), [.answer("p1", .text(Secret("x")))])
        _ = model.handle(.prompt(try prompt("prompt-code", id: "p2")))
        XCTAssertEqual(model.answer(1, Secret("")), [])
        XCTAssertEqual(model.answer(1, Secret("7")), [.answer("p2", .text(Secret("7")))])
    }

    /// Ids start again with a new daemon, windows do not: one never shows another login.
    func testAnOldWindowIsNeverUsedAgain() throws {
        var (model, _) = try asked("prompt-code")
        _ = model.handle(.link(.reconnecting(.lost)))
        XCTAssertEqual(model.windows, [])
        _ = model.handle(.state(try Fixtures.state("state-main")))
        _ = model.handle(.prompt(try prompt("prompt-code")))
        XCTAssertEqual(model.windows, [.login(2)])
        _ = model.show(
            try Fixtures.state("state-main"), sample: "x", prompt: try prompt("prompt-code"))
        XCTAssertEqual(model.windows, [.login(3)])
    }

    func testShowWindowBringsItToTheFront() throws {
        var model = try connected("state-login-in-menu-bar")
        _ = model.perform(.showHost("h1"))
        func title() -> String? {
            guard case .message(let message) = model.hostDetail?.body else { return nil }
            return message.title
        }
        XCTAssertEqual(title()?.plain, "Connecting to atlas-staging", "no window to show yet")
        _ = model.handle(.prompt(try prompt("prompt-code")))
        XCTAssertEqual(title()?.plain, "atlas-staging is waiting for you")
        XCTAssertEqual(model.perform(.showLogin("h1")), [.bringToFront(.login(1))])
        XCTAssertEqual(model.perform(.showLogin("h2")), [])
    }

    func testALoginInTheTerminalHasNoWindowHere() throws {
        var model = try connected("state-login-in-terminal")
        _ = model.perform(.showHost("h1"))
        XCTAssertEqual(model.windows, [])
        guard case .message(let message) = model.hostDetail?.body else { return XCTFail("none") }
        XCTAssertEqual(message.title, "Logging in from the terminal")
        XCTAssertEqual(message.choices, [])
        model.sent(.connect("h1"), id: "a1")
        let error = ActionError.loginElsewhere(clientId: "c2", client: .tui)
        _ = model.handle(.reply("a1", .failed(error, sshText: [])))
        XCTAssertEqual(model.windows, [])
        XCTAssertEqual(model.notice?.text, "A login to this host is already open in the terminal.")
    }

    /// The typed text goes to the daemon and nowhere else: not into the model, which the app
    /// publishes, compares and keeps, nor into anything printed or written on the way.
    func testWhatTheUserTypesIsNowhereButInTheAnswer() async throws {
        let marker = "marker-Pa55-word"
        let folder = try shortFolder(self)
        let path = folder.appendingPathComponent("d.sock").path
        let welcome = String(
            #"{"type":"welcome","protocol":1,"build":5,"client_id":"c1","verdict":"accepted"}"#)
        func line(_ name: String) throws -> String {
            let object = try JSONSerialization.jsonObject(with: Fixtures.data(name))
            return String(
                decoding: try JSONSerialization.data(withJSONObject: object), as: UTF8.self)
        }
        let (state, question) = (try line("state-login-in-menu-bar"), try line("prompt-code"))
        let heard = Box<[NSDictionary]>([])
        let daemon = try FakeDaemon(path) { peer, _ in
            _ = peer.read()
            for text in [welcome, state, question] { peer.send(text) }
            _ = peer.read()  // the environment
            heard.change { $0.append(peer.read()) }
            // The worst the daemon can do: say it again.
            peer.send(#"{"type":"closing","reason":"\#(marker)"}"#)
        }
        defer { daemon.stop() }
        let client = DaemonClient(socketPath: path, build: 1, environment: [:]) {
            StartedDaemon()
        }
        defer { client.close() }

        var printed = ""
        func look(_ value: Any) {
            print(value, String(reflecting: value), to: &printed)
            dump(value, to: &printed)
        }
        var model = PopoverModel()
        client.open()
        for await event in client.events {
            look(event)
            look(model.handle(event))
            look(model)
            if case .prompt = event {
                let effects = model.answer(1, Secret(marker))
                look(effects)
                look(try XCTUnwrap(model.loginWindow(1)))
                guard case .answer(let id, let answer) = effects.first else {
                    return XCTFail("no answer")
                }
                client.answer(id, answer)
            }
            if case .link(.updateNeeded) = event { break }
        }
        look(client)
        look(model.message as Any)
        XCTAssertTrue(printed.contains("Secret(hidden)"))
        XCTAssertFalse(printed.contains(marker))
        XCTAssertEqual(
            (heard.value.first?["answer"] as? NSDictionary)?["text"] as? String, marker)
        // Nothing next to the socket.
        XCTAssertEqual(
            try FileManager.default.contentsOfDirectory(atPath: folder.path)
                .filter { $0 != "d.sock" }, [])
    }

    // MARK: changed host key

    func testAChangedKeyHasOnlyTheCommandAndAnotherTry() throws {
        for (fixture, host, command) in [
            ("state-host-key-changed", "h1", "ssh-keygen -R 192.0.2.17"),
            ("state-host-key-changed-port", "h6", #"ssh-keygen -R "[203.0.113.5]:2222""#),
        ] as [(String, HostId, String)] {
            var model = try connected(fixture)
            XCTAssertEqual(model.windows, [], "only when the user asks")
            XCTAssertEqual(model.perform(.showKeyChange(host)), [.bringToFront(.keyChange)])
            let window = try XCTUnwrap(model.keyChangeWindow)
            XCTAssertEqual(window.command.value, command, "with the quotes that zsh needs")
            XCTAssertEqual(
                window.choices.map(\.command),
                [.copy(command), .send(.connect(host)), .close(.keyChange)])
            XCTAssertEqual(window.choices.map(\.isDefault), [false, false, true])
            XCTAssertEqual(model.perform(.copy(command)), [.copy(command)])
            XCTAssertEqual(model.keyChangeWindow?.choices[0].title, "Copied")
            XCTAssertEqual(model.perform(.close(.keyChange)), [])
            XCTAssertEqual(model.windows, [])
        }
        let state = try Fixtures.state("state-host-key-changed").changing("h1") {
            guard case .hostKeyChanged(var change) = $0.connection else { return }
            change.savedFingerprint = nil
            $0.connection = .hostKeyChanged(change)
        }
        var model = PopoverModel()
        _ = model.handle(.state(state))
        _ = model.perform(.showKeyChange("h1"))
        XCTAssertEqual(model.keyChangeWindow?.fingerprints[0].value, "It cannot be read.")
    }

    func testTheKeyWindowAfterAnotherTry() throws {
        let changed = try Fixtures.state("state-host-key-changed")
        let connecting = changed.changing("h1") { $0.connection = .connecting }
        func tried() throws -> PopoverModel {
            var model = try connected("state-host-key-changed")
            _ = model.perform(.showKeyChange("h1"))
            XCTAssertEqual(model.perform(.send(.connect("h1"))), [.send(.connect("h1"))])
            model.sent(.connect("h1"), id: "a1")
            _ = model.handle(.state(connecting))
            XCTAssertEqual(model.keyChangeWindow?.isTrying, true)
            XCTAssertEqual(model.keyChangeWindow?.choices.map(\.title), ["Copy Command", "Close"])
            return model
        }
        // Still the other key.
        var model = try tried()
        _ = model.handle(.state(changed))
        _ = model.handle(.reply("a1", .failed(.notConnected(.hostKeyChanged), sshText: [])))
        XCTAssertEqual(
            model.keyChangeWindow?.problem, "Tried again. The key is still not the saved one.")
        XCTAssertEqual(model.keyChangeWindow?.isTrying, false)
        // Connected.
        model = try tried()
        _ = model.handle(.state(try Fixtures.state("state-main")))
        _ = model.handle(.reply("a1", done))
        XCTAssertEqual(model.windows, [])
        // The old key is gone, so ssh asks about the new one.
        model = try tried()
        _ = model.handle(.prompt(try prompt("prompt-new-host-key")))
        XCTAssertEqual(model.windows, [.login(1)])
        // It does not come back by itself.
        _ = model.handle(.reply("a1", .failed(.loginCancelled(), sshText: [])))
        _ = model.handle(.state(changed))
        XCTAssertEqual(model.windows, [])
    }

    // MARK: quit

    func testQuitsAtOnceWithoutAnActiveTunnel() throws {
        for name in ["state-no-tunnels", "state-no-hosts"] {
            var model = try connected(name)
            XCTAssertEqual(model.quit(), [.quit], name)
            XCTAssertEqual(model.windows, [])
        }
        // Saved ones that do not run are not active, but an open port is, whatever it is called.
        var state = try Fixtures.state("state-main")
        for index in state.tunnels.indices {
            state.tunnels[index].status = .notRunning
            if !state.tunnels[index].isForward {
                state.tunnels[index].direction = .expose(
                    askedFor: .serverOnly, whoCanConnect: .nobody)
            }
        }
        var model = PopoverModel()
        _ = model.handle(.state(state))
        XCTAssertEqual(model.quit(), [.quit])
        for who in [WhoCanConnect.serverOnly, .notConfirmed, .anyone] {
            var model = PopoverModel()
            _ = model.handle(
                .state(
                    state.changing("t3") {
                        $0.direction = .expose(askedFor: .serverOnly, whoCanConnect: who)
                    }))
            XCTAssertEqual(model.quit(), [.bringToFront(.quit)], "\(who)")
            XCTAssertEqual(model.quitWindow?.warnings.count, who == .serverOnly ? 0 : 1)
        }
    }

    func testAsksBeforeItQuits() throws {
        var model = try connected()
        XCTAssertEqual(model.quit(), [.bringToFront(.quit)])
        let window = try XCTUnwrap(model.quitWindow)
        XCTAssertEqual(window.title, "Quit Forward Port with 4 active tunnels?")
        XCTAssertEqual(
            window.text.plain,
            "3 tunnels go to atlas-staging and 1 to pine-metrics. If you keep them running, no "
                + "menu bar icon shows them. The terminal version still does.")
        XCTAssertEqual(window.warnings, [])
        XCTAssertEqual(
            window.choices.map(\.title), ["Cancel", "Keep Running", "Stop Tunnels and Quit"])
        XCTAssertEqual(window.choices.map(\.isDefault), [false, false, true])
        XCTAssertEqual(window.choices.map(\.isCancel), [true, false, false])
        XCTAssertEqual(model.quit(), [.bringToFront(.quit)], "again")

        XCTAssertEqual(model.perform(.quitNow), [.quit], "the daemon hears nothing of it")
        XCTAssertEqual(model.perform(.close(.quit)), [])
        XCTAssertEqual(model.windows, [])
    }

    func testTheQuestionNamesEveryOpenPortOrTheirNumber() throws {
        var model = try connected("state-open-to-anyone")
        _ = model.quit()
        XCTAssertEqual(
            model.quitWindow?.warnings.map(\.plain),
            ["Port 3000 on atlas-staging is open to anyone who can reach it."])
        for (name, state) in try Fixtures.states() {
            let open = state.tunnels.filter {
                $0.whoCanConnect == .anyone || $0.whoCanConnect == .notConfirmed
            }
            let window = QuitWindow(.asking, state, isSample: false)
            XCTAssertEqual(window.warnings.count, open.count, name)
        }
        var state = try Fixtures.state("state-worst")
        for index in 0..<5 {
            state.tunnels[index].direction = .expose(
                askedFor: .anyone, whoCanConnect: index == 0 ? .notConfirmed : .anyone)
        }
        let window = QuitWindow(.asking, state, isSample: false)
        XCTAssertEqual(window.warnings.count, 4)
        XCTAssertTrue(window.warnings[0].contains("is open to anyone"), "the sure ones first")
        XCTAssertTrue(window.warnings[3].contains("may be open to anyone too"))
    }

    private func stopping() throws -> PopoverModel {
        var model = try connected()
        _ = model.quit()
        XCTAssertEqual(
            model.perform(.stopAndQuit), [.send(.stopAll), .startQuitTimer(1)])
        model.sent(.stopAll, id: "a9")
        XCTAssertEqual(model.quitWindow?.isBusy, true)
        return model
    }

    func testQuitsOnlyAfterTheReply() throws {
        var model = try stopping()
        XCTAssertEqual(model.handle(.state(try Fixtures.state("state-no-tunnels"))), [])
        XCTAssertEqual(model.handle(.reply("a9", done)), [.quit])
        // The list is what counts, not the word.
        model = try stopping()
        XCTAssertEqual(model.handle(.reply("a9", done)), [])
        XCTAssertEqual(model.quitWindow?.title, "Ports may still be open")
        XCTAssertTrue(model.quitWindow?.text.hasPrefix("4 tunnels did not stop") == true)
    }

    func testStaysOpenWhenTheTunnelsMayNotHaveStopped() throws {
        /// What the window says, and what happened instead of a good reply.
        typealias End = (inout PopoverModel) -> [PopoverModel.Effect]
        func event(_ event: DaemonClient.Event) -> End { { $0.handle(event) } }
        let timeIsUp: End = {
            $0.quitTimeIsUp(1)
            return []
        }
        let notSent: End = {
            $0.sent(.stopAll, id: nil)
            return []
        }
        var ends: [(String, End)] = [("within 10 seconds", timeIsUp), ("connection", notSent)]
        for (words, error) in [
            ("cannot write to its folder", ActionError.cannotSave),
            ("not all stopped", ActionError.needsLogin),
        ] {
            ends.append((words, event(.reply("a9", .failed(error, sshText: [])))))
        }
        ends.append(("connection", event(.link(.reconnecting(.lost)))))
        ends.append(("connection", event(.link(.failed(.noAnswer)))))
        for (words, end) in ends {
            var model = try stopping()
            XCTAssertEqual(end(&model), [], words)
            let window = try XCTUnwrap(model.quitWindow, words)
            XCTAssertEqual(window.title, "Ports may still be open")
            XCTAssertTrue(window.text.contains(words), window.text)
            XCTAssertTrue(window.text.hasSuffix("Forward Port has not quit."))
            XCTAssertFalse(window.isBusy)
            let titles = window.choices.map(\.title)
            XCTAssertEqual(
                titles,
                model.state == nil
                    ? ["Cancel", "Quit Anyway"] : ["Cancel", "Quit Anyway", "Try Again"])
            XCTAssertNotEqual(window.choices.first(where: \.isDefault)?.command, .quitNow)
        }
    }

    func testALateReplyDoesNotQuit() throws {
        var model = try stopping()
        model.quitTimeIsUp(1)
        // Another try waits for the reply that is still to come.
        XCTAssertEqual(model.perform(.stopAndQuit), [.startQuitTimer(2)])
        model.quitTimeIsUp(1)
        XCTAssertEqual(model.quitWindow?.isBusy, true, "the first timer has no say any more")
        model.quitTimeIsUp(2)
        _ = model.handle(.state(try Fixtures.state("state-no-tunnels")))
        XCTAssertEqual(model.handle(.reply("a9", done)), [])
        XCTAssertEqual(model.quitWindow?.text, "No tunnel is active any more.")
        XCTAssertEqual(model.quitWindow?.choices.last?.command, .quitNow)

        // Called off: the tunnels stop, the app stays.
        model = try stopping()
        _ = model.perform(.close(.quit))
        _ = model.handle(.state(try Fixtures.state("state-no-tunnels")))
        XCTAssertEqual(model.handle(.reply("a9", done)), [])
        XCTAssertEqual(model.windows, [])
        model = try stopping()
        _ = model.perform(.close(.quit))
        XCTAssertEqual(model.handle(.reply("a9", .failed(.other, sshText: ["x"]))), [])
        XCTAssertEqual(model.notice?.sshText, ["x"])
    }

    func testAsksWhenNobodyCanTell() throws {
        for link in [Link.starting, .reconnecting(.lost), .failed(.noAnswer)] {
            var model = PopoverModel()
            _ = model.handle(.link(link))
            XCTAssertEqual(model.quit(), [.bringToFront(.quit)])
            let window = try XCTUnwrap(model.quitWindow)
            XCTAssertTrue(window.text.contains("cannot see your tunnels"))
            XCTAssertEqual(window.choices.map(\.title), ["Cancel", "Quit Anyway"])
            XCTAssertEqual(window.choices.map(\.isDefault), [true, false])
        }
        // The question changes with what is known.
        var model = PopoverModel()
        _ = model.quit()
        _ = model.handle(.state(try Fixtures.state("state-main")))
        XCTAssertEqual(model.quitWindow?.choices.last?.command, .stopAndQuit)
        _ = model.handle(.state(try Fixtures.state("state-no-tunnels")))
        XCTAssertEqual(model.quitWindow?.text, "No tunnel is active any more.")
    }

    // MARK: sample data

    func testSampleDataShowsEveryWindow() throws {
        let data = SampleData(folder: Fixtures.folder)
        XCTAssertEqual(
            data.windows.map(\.title),
            [
                "Code", "Jump host password", "Key passphrase", "New host key", "Password again",
                "Proxy command", "Server imitates", "Login failed", "Settings",
                "Settings need approval",
                "Add host", "Add host name taken",
            ])
        let inMenuBar = try XCTUnwrap(data.samples.first { $0.title == "Login in menu bar" })
        for sample in data.windows + [inMenuBar] {
            if data.window(of: sample) != nil { continue }  // see SettingsTests
            let state = try XCTUnwrap(data.state(of: sample), sample.file)
            let prompt = try XCTUnwrap(data.prompt(of: sample), sample.file)
            var model = PopoverModel()
            _ = model.show(state, sample: sample.title, prompt: prompt)
            XCTAssertEqual(model.windows, [.login(1)])
            _ = model.perform(.showHost(prompt.hostId))
            if sample.title == "Login failed" {
                let window = try XCTUnwrap(model.loginWindow(1))
                XCTAssertEqual(window.title.plain, "atlas-staging refused the login")
                XCTAssertEqual(window.quote?.lines.count, 1)
                XCTAssertEqual(model.perform(.tryLoginAgain(1)), [])
                XCTAssertEqual(model.notice, .sampleOnly)
                XCTAssertEqual(model.windows, [])
                continue
            }
            model.pauseIsOver(1)
            let isNewKey = model.loginWindow(1)?.field == nil
            let effects =
                isNewKey ? model.perform(.trustHostKey(1)) : model.answer(1, Secret("x"))
            XCTAssertEqual(effects, [])
            XCTAssertEqual(model.notice, .sampleOnly, "tells a send from a cancel")
            XCTAssertEqual(model.windows, [])
            // It can be shown again.
            XCTAssertEqual(
                model.perform(.showLogin(prompt.hostId)),
                [.startPause(2), .bringToFront(.login(2))])
            XCTAssertEqual(model.close(.login(2)), [])
            XCTAssertNil(model.notice)
        }
        let main = try XCTUnwrap(data.samples.first)
        XCTAssertNil(data.prompt(of: main))
        var model = PopoverModel()
        _ = model.show(try Fixtures.state("state-host-key-changed"), sample: "x")
        _ = model.perform(.showKeyChange("h1"))
        XCTAssertEqual(model.perform(.send(.connect("h1"))), [])
        XCTAssertEqual(model.windows, [])
    }

    /// The real tunnels are out of sight then, so nothing may claim to stop them.
    func testQuitWithSampleData() throws {
        var model = PopoverModel()
        _ = model.show(try Fixtures.state("state-open-to-anyone"), sample: "x")
        XCTAssertEqual(model.quit(), [.bringToFront(.quit)])
        XCTAssertEqual(model.quitWindow?.warnings.count, 1)
        XCTAssertTrue(model.quitWindow?.text.hasSuffix(QuitWindow.onlySamples) == true)
        XCTAssertEqual(model.perform(.stopAndQuit), [])
        XCTAssertEqual(model.windows, [])
        XCTAssertEqual(model.notice, .sampleOnly)

        _ = model.show(try Fixtures.state("state-no-tunnels"), sample: "x")
        XCTAssertEqual(model.quit(), [.bringToFront(.quit)])
        XCTAssertTrue(model.quitWindow?.text.contains(QuitWindow.onlySamples) == true)
        XCTAssertEqual(model.perform(.quitNow), [.quit])
    }
}
