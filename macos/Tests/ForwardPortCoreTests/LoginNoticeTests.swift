import XCTest

@testable import ForwardPortCore

/// A security key to touch, a changed key of a jump host, a login that nobody answered, and a
/// question from a `ProxyCommand`.
final class LoginNoticeTests: XCTestCase {
    private static let touch =
        "Touch your security key. ssh is waiting for it: ED25519-SK "
        + "SHA256:q7VxN2mPzR4tYb8KcLw0HsJd5fGa1eUo9iXn3vTyMkE"

    private func connected(_ state: DaemonState) -> PopoverModel {
        var model = PopoverModel()
        _ = model.handle(.link(.connected("c1")))
        _ = model.handle(.state(state))
        return model
    }

    private func prompt(_ name: String) throws -> Prompt {
        guard case .prompt(let prompt) = try Wire.read(try Fixtures.data(name)) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return prompt
    }

    func testSaysToTouchTheSecurityKey() throws {
        let state = try Fixtures.state("state-touch-key")
        let page = try XCTUnwrap(HostDetail("h7", in: state, clientId: "c1"))
        XCTAssertEqual(page.touch?.text.plain, Self.touch)
        XCTAssertNil(page.touch?.choice)
        XCTAssertNil(HostDetail("h1", in: state, clientId: "c1")?.touch)

        // Also in the window of a login to that host, without a field of its own.
        var model = connected(state)
        var question = try prompt("prompt-code")
        question.hostId = "h7"
        _ = model.handle(.prompt(question))
        XCTAssertEqual(model.loginWindow(1)?.touch?.plain, Self.touch)
        _ = model.handle(
            .state(state.changing("h7") { (host: inout RemoteHost) in host.touchKey = nil }))
        XCTAssertNil(model.loginWindow(1)?.touch)
    }

    func testNamesTheJumpHostWhoseKeyChanged() throws {
        let state = try Fixtures.state("state-host-key-changed-jump")
        let host = try XCTUnwrap(
            state.hosts.first {
                if case .hostKeyChanged = $0.connection { true } else { false }
            })
        guard case .hostKeyChanged(let change) = host.connection else { return XCTFail() }
        var model = connected(state)
        _ = model.perform(.showKeyChange(host.id))
        let window = try XCTUnwrap(model.keyChangeWindow)
        XCTAssertEqual(window.title.plain, "The host key of edge-gate changed")
        XCTAssertEqual(
            window.text.plain,
            "Forward Port did not connect to \(host.name). edge-gate, a server on the way there, "
                + "may have been reinstalled, or someone may be intercepting the connection.")
        XCTAssertEqual(
            window.fingerprints.map(\.value), [change.savedFingerprint, change.fingerprint])
        XCTAssertEqual(window.command.value, change.removeCommand)
        // Nothing accepts the new key.
        XCTAssertEqual(
            window.choices.map(\.command),
            [.copy(change.removeCommand), .send(.connect(host.id)), .close(.keyChange)])
        XCTAssertEqual(
            HostDetail.keyChanged(host).title.plain, "The host key of edge-gate changed")
    }

    func testSaysTriedAgainOnlyOfTheKeyThatWasTried() throws {
        let state = try Fixtures.state("state-host-key-changed-jump")
        let host = try XCTUnwrap(
            state.hosts.first {
                if case .hostKeyChanged = $0.connection { true } else { false }
            })
        guard case .hostKeyChanged(var other) = host.connection else { return XCTFail() }
        other.jumpHost = nil
        other.fingerprint = "SHA256:another"
        let next = state.changing(host.id) { (host: inout RemoteHost) in
            host.connection = .hostKeyChanged(other)
        }
        for (after, problem) in [
            (state, "Tried again. The key is still not the saved one."), (next, nil),
        ] {
            var model = connected(state)
            _ = model.perform(.showKeyChange(host.id))
            model.sent(.connect(host.id), id: "a1")
            // The state comes before the reply.
            _ = model.handle(.state(after))
            _ = model.handle(
                .reply("a1", .failed(.notConnected(.hostKeyChanged), sshText: [])))
            XCTAssertEqual(try XCTUnwrap(model.keyChangeWindow).problem, problem)
        }
    }

    func testKeepsTheWindowOfALoginThatNobodyAnswered() throws {
        var model = connected(try Fixtures.state("state-login-in-menu-bar"))
        model.sent(.connect("h1"), id: "a1")
        _ = model.handle(.prompt(try prompt("prompt-code")))
        _ = model.handle(.reply("a1", .failed(.loginCancelled(timedOut: true), sshText: [])))
        let window = try XCTUnwrap(model.loginWindow(1))
        XCTAssertEqual(window.text, "Nobody answered for two minutes, so the login was cancelled.")
        XCTAssertNil(window.field)
        XCTAssertEqual(window.choices.map(\.title), ["Try Again", "Close"])
        XCTAssertNil(model.notice)
    }

    func testAQuestionFromAProxyCommandDoesNotSayWhereItComesFrom() throws {
        var model = connected(try Fixtures.state("state-login-in-menu-bar"))
        _ = model.handle(.prompt(try prompt("prompt-proxy-command")))
        let window = try XCTUnwrap(model.loginWindow(1))
        XCTAssertEqual(
            window.text.plain,
            "A program in your SSH config asks this on the way to atlas-staging. It may come from "
                + "another server.")
        let all = Drawing.text(window).joined(separator: "\n")
        XCTAssertFalse(all.contains("comes from atlas-staging"), all)
        XCTAssertFalse(all.contains("deploy@atlas-staging"), all)
        XCTAssertEqual(
            window.warning,
            "Nobody knows which server gets this answer. If it asks for the passphrase of a key, "
                + "click Cancel, run ssh-add in Terminal for that key, and try again.")
    }
}
