/// A login of this app that waits for the user, from its first question to the reply. One that
/// failed stays until the user has read why.
struct Login: Equatable, Sendable {
    let id: Int
    var prompt: Prompt
    /// What the window shows now, never used twice.
    var question = 0
    /// Runs for `pauseSeconds` after a new question, and after the window got the keyboard.
    var pause: Pause?
    var isPaused: Bool { pause != nil }
    /// The answer is on its way, and no new question has come yet.
    var isAnswered = false
    var failure: LoginFailure?

    struct Pause: Equatable, Sendable {
        /// Never used twice.
        let number: Int
        /// The text in the field is from before the pause, so not even that may be sent.
        let holdsText: Bool
    }
}

struct LoginFailure: Equatable, Sendable {
    let message: Message
    /// What the login was for.
    let action: DaemonAction
}

/// The question of one login, or why the login failed. What the user types is not in here and
/// nowhere else in the model: the view holds it until it is sent.
public struct LoginWindow: Equatable, Sendable {
    /// Another number means another question: whatever is in the field belongs to the old one.
    public let question: Int
    public let title: String
    /// Our own words.
    public let text: String
    /// What the server or ssh wrote, apart from our own words. `nil` when they wrote nothing
    /// of this.
    public private(set) var quote: Quote?
    public private(set) var fingerprint: Fact?
    /// With a warning sign: ssh waits for a security key. Nothing to type for it.
    public let touch: String?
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
    public let isFailed: Bool
    private let isPaused: Bool
    private let holdsText: Bool
    /// The answer is on its way: nothing can be typed or sent.
    public let isWaiting: Bool

    public struct Quote: Equatable, Sendable {
        public let title: String
        public let lines: [String]
        /// Goes in a field that scrolls and starts at the end, where the question is. It only
        /// keeps the window small: nothing is ever cut.
        public let isLong: Bool

        init(_ title: String, _ lines: [String]) {
            self.title = title
            self.lines = lines.isEmpty ? ["(no text)"] : lines
            let length = lines.reduce(0) { $0 + $1.count }
            isLong = lines.count > 6 || length > 300
        }
    }

    public static let waiting = "Logging in…"
    static let once = "Used once and not saved."

    /// `keyChanged` is for a failed login: the window with the details can be shown.
    init(
        _ login: Login, hostName: String, keyChanged: Bool, touchKey: String?, opens: String? = nil
    ) {
        question = login.question
        isPaused = login.isPaused
        holdsText = login.pause?.holdsText == true
        isFailed = login.failure != nil
        touch = login.failure == nil ? touchKey.map(Words.touch) : nil
        if let message = login.failure?.message {
            title = message.title
            var opensMore = false
            // Only a connect opens the stopped tunnels, and only "Try Again" sends one.
            if !keyChanged, case .connect = login.failure?.action, let opens {
                text = message.text + " " + opens
                opensMore = true
            } else {
                text = message.text
            }
            quote =
                message.sshText.isEmpty ? nil : Quote(Message.sshTextTitle, message.sshText)
            isWaiting = false
            let next =
                keyChanged
                ? Choice(
                    "Show Details…", .showKeyChange(login.prompt.hostId),
                    isEnabled: !login.isPaused)
                : Choice("Try Again", .tryLoginAgain(login.id), isEnabled: !login.isPaused)
            // Also Close, or the Return after a password takes the reason away unread.
            let buttons = [
                next,
                Choice(
                    "Close", .close(.login(login.id)), isDefault: true,
                    isEnabled: !login.isPaused),
            ]
            choices = opensMore ? buttons.connectingOpensToAnyone() : buttons
            return
        }
        let ask = login.prompt
        let server = ask.loginHost
        let account = "\(ask.loginUser)@\(server)".isolated
        // The login may be for another server than the one the user picked.
        let onTheWay =
            server == hostName ? "" : " This login is needed on the way to \(hostName.isolated)."
        isWaiting = login.isAnswered
        let refused = "The server did not accept that. Try again."
        var trust: [Choice] = []

        switch ask.question {
        case .newHostKey(let key):
            title = "First connection to \(account)"
            text =
                "Is this really \(server.isolated)? This Mac has not connected to \(key.address.isolated) before. "
                + "Compare this fingerprint with one from the person who runs the server."
                + onTheWay
            fingerprint = Fact("\(key.keyType) fingerprint", key.fingerprint)
            note =
                "If you trust it, it is saved in \(key.knownHostsFile.isolated) and you are not asked "
                + "again."
            if !login.isAnswered {
                trust = [
                    Choice(
                        "Trust and Connect", .trustHostKey(login.id), isEnabled: !login.isPaused)
                ]
            }
        case .keyPassphrase(let file):
            title = "Unlock your key for \(account)"
            text =
                "Your key \(file.isolated) is locked. ssh on this Mac needs its passphrase to log in to "
                + "\(server.isolated).\(onTheWay)"
            field = "Passphrase"
            problem = ask.wrongAnswer ? "That did not unlock the key. Try again." : nil
            note = Self.once
            send = "Unlock"
            needsText = true
        case .password:
            title = "Password for \(account)"
            text =
                "\(server.isolated) asks for the password of \(ask.loginUser.isolated).\(onTheWay)"
            field = "Password"
            problem = ask.wrongAnswer ? refused : nil
            warning = "This goes to \(server.isolated), so never type the passphrase of a key here."
            note = Self.once
            send = "Send"
            needsText = true
        case .serverSays(let lines) where ask.fromProxyCommand == true:
            title = "A question on the way to \(server.isolated)"
            text =
                "A program in your SSH config asks this on the way to \(server.isolated). It may come "
                + "from another server."
            quote = Quote("It asks:", lines)
            field = "Your answer"
            problem = ask.wrongAnswer ? "That was not accepted. Try again." : nil
            warning =
                "Nobody knows which server gets this answer. If it asks for the passphrase of a "
                + "key, click Cancel, run ssh-add in Terminal for that key, and try again."
            note = Self.once
            send = "Send"
        case .serverSays(let lines):
            title = "Log in to \(account)"
            text = "The server asks a question before it lets you in.\(onTheWay)"
            quote = Quote("The server says:", lines)
            field = "Your answer"
            problem = ask.wrongAnswer ? refused : nil
            // Whatever it says: a server can imitate any other question.
            warning =
                "This question comes from \(server.isolated), so never answer with the passphrase of a "
                + "key."
            note = Self.once
            send = "Send"
        }
        // Return sends what is in the field. Without a field it must never trust a server.
        choices =
            trust + [Choice("Cancel", .close(.login(login.id)), isDefault: field == nil)]
    }

    /// An empty answer waits for the pause: it can be the second Return of the answer before.
    /// When the window has just got the keyboard from another one, so does every answer.
    public func canSend(isEmpty: Bool) -> Bool {
        !isWaiting && !holdsText && !(isEmpty && (needsText || isPaused))
    }
}

extension PopoverModel {
    /// How long a new question holds back what a double click or a double Return would do to
    /// it: trust a second key, or send an empty answer, before anyone can have read it.
    public static let pauseSeconds = 1

    public func loginWindow(_ id: Int) -> LoginWindow? {
        guard let login = logins.values.first(where: { $0.id == id }) else { return nil }
        let host = state?.host(login.prompt.hostId)
        return LoginWindow(
            login, hostName: host?.name ?? login.prompt.loginHost,
            keyChanged: host.flatMap(ShownKeyChange.init) != nil, touchKey: host?.touchKey,
            opens: state?.connectingOpensToAnyone(login.prompt.hostId, "Trying again"))
    }

    /// `pauseSeconds` after the effect `startPause`, with its number.
    public mutating func pauseIsOver(_ number: Int) {
        for (action, login) in logins where login.pause?.number == number {
            logins[action]?.pause = nil
        }
    }

    /// The window shows something else from now on.
    private mutating func showsNew(_ action: ActionId) -> [Effect] {
        questionCount += 1
        logins[action]?.question = questionCount
        return pause(action, holdsText: false)
    }

    private mutating func pause(_ action: ActionId, holdsText: Bool) -> [Effect] {
        pauseCount += 1
        logins[action]?.pause = Login.Pause(number: pauseCount, holdsText: holdsText)
        return [.startPause(pauseCount)]
    }

    /// The window that had it may have closed because of a Return, and a second one can still be
    /// on its way: it must not send what the user left in this window.
    public mutating func windowGotKeyboard(_ window: AppWindow) -> [Effect] {
        guard case .login(let id) = window,
            let (action, login) = logins.first(where: { $0.value.id == id }), !login.isAnswered
        else { return [] }
        // A question that has just come has an empty field: what is in it then is typed since.
        return pause(action, holdsText: login.pause.map(\.holdsText) ?? true)
    }

    /// False when `answer` would do nothing with it. The field keeps its text then.
    public func canAnswer(_ id: Int, _ typed: Secret) -> Bool {
        loginWindow(id)?.canSend(isEmpty: typed.reveal().isEmpty) == true
    }

    /// What the user typed goes on as a secret and is not kept.
    public mutating func answer(_ id: Int, _ typed: Secret) -> [Effect] {
        guard canAnswer(id, typed) else { return [] }
        return answer(id, .text(typed)) { if case .newHostKey = $0 { false } else { true } }
    }

    mutating func trustHostKey(_ id: Int) -> [Effect] {
        guard !logins.values.contains(where: { $0.id == id && $0.isPaused }) else { return [] }
        return answer(id, .trustHostKey) { if case .newHostKey = $0 { true } else { false } }
    }

    private mutating func answer(
        _ id: Int, _ answer: Answer, fits: (Question) -> Bool
    ) -> [Effect] {
        guard let (action, login) = logins.first(where: { $0.value.id == id }),
            !login.isAnswered, login.failure == nil, fits(login.prompt.question)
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
        dropFailedLogins { login, _ in login.prompt.hostId == prompt.hostId }
        let id = logins[prompt.actionId]?.id
        if id == nil { loginCount += 1 }
        logins[prompt.actionId] = Login(id: id ?? loginCount, prompt: prompt)
        return showsNew(prompt.actionId)
    }

    /// The reply to the action of a login. A window that closes by itself hands the keyboard to
    /// another one, in the middle of a password, so a login that failed keeps its window.
    mutating func loginEnded(
        _ id: ActionId, _ outcome: Outcome, _ action: DaemonAction?
    ) -> [Effect] {
        guard case .failed(let error, let text) = outcome,
            error != .loginCancelled(timedOut: false)
        else {
            logins[id] = nil
            // An old failure is out of date when the same thing has worked.
            if case .done = outcome { dropFailedLogins { $1.action == action } }
            return []
        }
        guard let host = logins[id]?.prompt.hostId else { return [] }
        let action = action ?? .connect(host)
        var message = failure(error, sshText: text, host, action)
        if case .refused(let refusal, _) = error, refusal.ownWords(text) != nil {
            message.sshText = []
        }
        logins[id]?.isAnswered = false
        logins[id]?.failure = LoginFailure(message: message, action: action)
        return showsNew(id)
    }

    /// The sentence that the popover has for it, where there is one.
    private func failure(
        _ error: ActionError, sshText: [String], _ id: HostId, _ action: DaemonAction
    ) -> Message {
        if case .loginCancelled = error {
            return Message(
                "The login was cancelled",
                "Nobody answered for two minutes, so the login was cancelled.")
        }
        if let host = state?.host(id) {
            var reason: ConnectFailure?
            switch (error, host.connection) {
            case (.notConnected, .hostKeyChanged):
                return HostDetail.keyChanged(host)
            case (.notConnected(let why), _): reason = why
            // The login has worked, and what came after it has not.
            case (_, .connected): break
            case (.other, _), (.needsLogin, _): reason = .other
            default: break
            }
            if let reason { return HostDetail.failed(reason, host, sshText: sshText) }
        }
        let notice = state.flatMap { Notice(error, sshText: sshText, to: action, in: $0) }
        let name = state?.host(id)?.name ?? "this host"
        return Message(
            "That did not work",
            notice.map(\.text).flatMap { error == .other ? nil : $0 }
                ?? "The menu bar window shows more about \(name.isolated).", sshText: sshText)
    }

    mutating func dropFailedLogins(where isOld: (Login, LoginFailure) -> Bool) {
        logins = logins.filter { _, login in
            login.failure.map { !isOld(login, $0) } ?? true
        }
    }

    mutating func tryLoginAgain(_ id: Int) -> [Effect] {
        guard let (key, login) = logins.first(where: { $0.value.id == id }),
            let action = login.failure?.action
        else { return [] }
        logins[key] = nil
        return perform(.send(action))
    }

    /// The daemon ignores an answer to a question that has one already, so a login that is
    /// closed after that is cancelled at its next question.
    mutating func closeLogin(_ id: Int) -> [Effect] {
        guard let (action, login) = logins.first(where: { $0.value.id == id }) else { return [] }
        logins[action] = nil
        guard sample == nil, login.failure == nil else { return [] }
        closedLogins.insert(action)
        return login.isAnswered ? [] : [.answer(login.prompt.id, .cancel)]
    }

    mutating func showLogin(_ host: HostId) -> [Effect] {
        var effects: [Effect] = []
        if logins.isEmpty, let prompt = samplePrompt, prompt.hostId == host {
            effects = asked(prompt)
        }
        let open = logins.values.filter { $0.prompt.hostId == host && $0.failure == nil }
            .map(\.id).min()
        return effects + (open.map { [.bringToFront(.login($0))] } ?? [])
    }

    /// Whether "Show Window" has a window to show.
    func hasLogin(_ host: HostId) -> Bool {
        samplePrompt?.hostId == host
            || logins.values.contains {
                $0.prompt.hostId == host && $0.failure == nil
            }
    }
}
