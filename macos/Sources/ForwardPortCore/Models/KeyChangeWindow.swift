/// The host whose changed key the user looks at. Kept while it is tried again, when the state
/// has no word of the change.
struct ShownKeyChange: Equatable, Sendable {
    let host: HostId
    let name: String
    let change: KeyChange
    var isCopied = false
    /// The change that was on screen at the last try.
    var tried: KeyChange?
    /// Tried again, and it is still the other key. Another change is news of its own.
    var wasTried: Bool { tried == change }

    init?(_ host: RemoteHost) {
        guard case .hostKeyChanged(let change) = host.connection else { return nil }
        self.host = host.id
        name = host.name
        self.change = change
    }
}

/// What changed, and the way on. There is no button that accepts the new key.
public struct KeyChangeWindow: Equatable, Sendable {
    public let title: String
    public let text: String
    public let fingerprints: [Fact]
    public let advice: String
    public let command: Fact
    /// After another try.
    public let problem: String?
    public let isTrying: Bool
    /// At "Try Again": connecting also opens ports to anyone.
    public let opens: String?
    public let choices: [Choice]

    public static let trying = "Connecting…"

    init(_ shown: ShownKeyChange, isTrying: Bool, opens: String? = nil) {
        let change = shown.change
        title = "The host key of \((change.jumpHost ?? shown.name).isolated) changed"
        text =
            change.jumpHost.map {
                "Forward Port did not connect to \(shown.name.isolated). \($0.isolated), a server on the way there, "
                    + "may have been reinstalled, or someone may be intercepting the connection."
            }
            ?? "Forward Port did not connect. The server may have been reinstalled, or someone "
            + "may be intercepting the connection."
        fingerprints = [
            Fact("Saved fingerprint", change.savedFingerprint ?? "It cannot be read."),
            Fact("\(change.keyType) fingerprint now", change.fingerprint),
        ]
        advice =
            "Ask the person who runs the server. If the change is expected, remove the old key in "
            + "Terminal, then try again:"
        // As the daemon wrote it: it knows the name ssh saved the key under, and the quotes.
        command = Fact("Command", change.removeCommand)
        problem =
            shown.wasTried && !isTrying ? "Tried again. The key is still not the saved one." : nil
        self.isTrying = isTrying
        self.opens = isTrying ? nil : opens
        let buttons =
            [
                Choice(
                    shown.isCopied ? "Copied" : "Copy Command", label: "Copy Command",
                    .copy(change.removeCommand))
            ]
            + (isTrying ? [] : [Choice("Try Again", .send(.connect(shown.host)))])
            + [Choice("Close", .close(.keyChange), isDefault: true)]
        choices = self.opens == nil ? buttons : buttons.connectingOpensToAnyone()
    }
}

extension PopoverModel {
    public var keyChangeWindow: KeyChangeWindow? {
        keyChange.map { shown in
            KeyChangeWindow(
                shown, isTrying: isPending(.connect(shown.host)),
                opens: state?.connectingOpensToAnyone(shown.host, "Trying again"))
        }
    }

    mutating func showKeyChange(_ host: HostId) -> [Effect] {
        guard let change = state?.host(host).flatMap(ShownKeyChange.init) else { return [] }
        if keyChange?.host != host { keyChange = change }
        dropFailedLogins { login, _ in login.prompt.hostId == host }
        return [.bringToFront(.keyChange)]
    }

    /// After every state and every reply.
    mutating func updateKeyChange() {
        guard let old = keyChange else { return }
        if var new = state?.host(old.host).flatMap(ShownKeyChange.init) {
            new.isCopied = old.isCopied && old.change == new.change
            new.tried = old.tried
            keyChange = new
        } else if !isPending(.connect(old.host)) {
            keyChange = nil
        }
    }
}
