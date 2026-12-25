/// A login of this app that waits for the user, from its first question to the reply.
struct Login: Equatable, Sendable {
    let id: Int
    var prompt: Prompt
    /// The answer is on its way, and no new question has come yet.
    var isAnswered = false
}

/// The question of one login. What the user types is not in here and nowhere else in the
/// model: the view holds it until it is sent.
public struct LoginWindow: Equatable, Sendable {
    /// Another one means another question: whatever is in the field belongs to the old one.
    public let prompt: PromptId
    public let title: String
    /// Our own words.
    public let text: String
    /// What the server wrote, apart from our own words. `nil` when it wrote nothing of this.
    public private(set) var quote: Quote?
    public private(set) var fingerprint: Fact?
    /// The label of the field. Missing when there is nothing to type.
    public private(set) var field: String?
    /// Below the field, after an answer that was not accepted.
    public private(set) var problem: String?
    /// With a warning sign.
    public private(set) var warning: String?
    public private(set) var note: String?
    public private(set) var send: String?
    /// False when an empty answer can be right, because only the server knows.
    public private(set) var needsText = false
    /// The other buttons.
    public let choices: [Choice]
    /// The answer is on its way: nothing can be typed or sent.
    public let isWaiting: Bool

    public struct Quote: Equatable, Sendable {
        public let lines: [String]
        /// Too long for the window. The question is at the end of it.
        public let isLong: Bool

        init(_ lines: [String]) {
            self.lines = lines.isEmpty ? ["(no text)"] : lines
            let length = lines.reduce(0) { $0 + $1.count }
            isLong = lines.count > 6 || length > 300
        }
    }

    public static let quoteTitle = "The server says:"
    public static let waiting = "Logging in…"
    static let once = "Used once and not saved."

    init(_ login: Login, hostName: String) {
        let ask = login.prompt
        let server = ask.loginHost
        let account = "\(ask.loginUser)@\(server)"
        // The login may be for another server than the one the user picked.
        let onTheWay =
            server == hostName ? "" : " This login is needed on the way to \(hostName)."
        prompt = ask.id
        isWaiting = login.isAnswered
        let refused = "The server did not accept that. Try again."
        var trust: [Choice] = []

        switch ask.question {
        case .newHostKey(let key):
            title = "First connection to \(account)"
            text =
                "Is this really \(server)? This Mac has not connected to \(key.address) before. "
                + "Compare this fingerprint with one from the person who runs the server."
                + onTheWay
            fingerprint = Fact("\(key.keyType) fingerprint", key.fingerprint)
            note =
                "If you trust it, it is saved in \(key.knownHostsFile) and you are not asked "
                + "again."
            if !login.isAnswered {
                trust = [Choice("Trust and Connect", .trustHostKey(login.id))]
            }
        case .keyPassphrase(let file):
            title = "Unlock your key for \(account)"
            text =
                "Your key \(file) is locked. ssh on this Mac needs its passphrase to log in to "
                + "\(server).\(onTheWay)"
            field = "Passphrase"
            problem = ask.wrongAnswer ? "That did not unlock the key. Try again." : nil
            note = Self.once
            send = "Unlock"
            needsText = true
        case .password:
            title = "Password for \(account)"
            text = "\(server) asks for the password of \(ask.loginUser).\(onTheWay)"
            field = "Password"
            problem = ask.wrongAnswer ? refused : nil
            warning = "This goes to \(server), so never type the passphrase of a key here."
            note = Self.once
            send = "Send"
            needsText = true
        case .serverSays(let lines):
            title = "Log in to \(account)"
            text = "The server asks a question before it lets you in.\(onTheWay)"
            quote = Quote(lines)
            field = "Your answer"
            problem = ask.wrongAnswer ? refused : nil
            // Whatever it says: a server can imitate any other question.
            warning =
                "This question comes from \(server), so never answer with the passphrase of a "
                + "key."
            note = Self.once
            send = "Send"
        }
        // Return sends what is in the field. Without a field it must never trust a server.
        choices =
            trust + [Choice("Cancel", .close(.login(login.id)), isDefault: field == nil)]
    }

    public func canSend(isEmpty: Bool) -> Bool { !isWaiting && !(needsText && isEmpty) }
}

extension PopoverModel {
    public func loginWindow(_ id: Int) -> LoginWindow? {
        guard let login = logins.values.first(where: { $0.id == id }) else { return nil }
        let host = state?.host(login.prompt.hostId)?.name
        return LoginWindow(login, hostName: host ?? login.prompt.loginHost)
    }

    /// What the user typed goes on as a secret and is not kept.
    public mutating func answer(_ id: Int, _ typed: Secret) -> [Effect] {
        answer(id, .text(typed)) { if case .newHostKey = $0 { false } else { true } }
    }

    mutating func trustHostKey(_ id: Int) -> [Effect] {
        answer(id, .trustHostKey) { if case .newHostKey = $0 { true } else { false } }
    }

    private mutating func answer(
        _ id: Int, _ answer: Answer, fits: (Question) -> Bool
    ) -> [Effect] {
        guard let (action, login) = logins.first(where: { $0.value.id == id }),
            !login.isAnswered, fits(login.prompt.question)
        else { return [] }
        guard sample == nil else {
            logins[action] = nil
            notice = .sampleOnly
            return []
        }
        logins[action]?.isAnswered = true
        return [.answer(login.prompt.id, answer)]
    }

    /// A new question takes the place of the one before it, in the same window.
    mutating func asked(_ prompt: Prompt) -> [Effect] {
        guard !closedLogins.contains(prompt.actionId) else {
            return [.answer(prompt.id, .cancel)]
        }
        // The old key is gone, so its window has done its work.
        if keyChange?.host == prompt.hostId { keyChange = nil }
        let id = logins[prompt.actionId]?.id
        if id == nil { loginCount += 1 }
        logins[prompt.actionId] = Login(id: id ?? loginCount, prompt: prompt)
        return []
    }

    /// The daemon ignores an answer to a question that has one already, so a login that is
    /// closed after that is cancelled at its next question.
    mutating func closeLogin(_ id: Int) -> [Effect] {
        guard let (action, login) = logins.first(where: { $0.value.id == id }) else { return [] }
        logins[action] = nil
        guard sample == nil else { return [] }
        closedLogins.insert(action)
        return login.isAnswered ? [] : [.answer(login.prompt.id, .cancel)]
    }

    mutating func showLogin(_ host: HostId) -> [Effect] {
        if logins.isEmpty, let prompt = samplePrompt, prompt.hostId == host { _ = asked(prompt) }
        let open = logins.values.filter { $0.prompt.hostId == host }.map(\.id).min()
        return open.map { [.bringToFront(.login($0))] } ?? []
    }

    /// Whether "Show Window" has a window to show.
    func hasLogin(_ host: HostId) -> Bool {
        samplePrompt?.hostId == host || logins.values.contains { $0.prompt.hostId == host }
    }
}
