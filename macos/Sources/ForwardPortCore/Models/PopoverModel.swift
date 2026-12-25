import Foundation

/// Everything the popover knows and every decision it takes. The app hands in what happens
/// (events, clicks) and carries out the effects that come back.
public struct PopoverModel: Equatable, Sendable {
    public enum Screen: Equatable, Sendable {
        case hosts
        case host(HostId)
        case tunnels(HostId?)
    }

    public enum Effect: Equatable, Sendable {
        /// Give the id that the client returns to `sent`.
        case send(DaemonAction)
        case answer(PromptId, Answer)
        case copy(String)
        case openInBrowser(URL)
        /// Make a new client and open it.
        case connectAgain
        case addHost
        case openNetworkSettings
        /// A new window comes to the front by itself; this is for one that is open already.
        case bringToFront(AppWindow)
        /// Call `quitTimeIsUp` with this number after `quitSeconds`.
        case startQuitTimer(Int)
        /// Call `pauseIsOver` with this number after `pauseSeconds`.
        case startPause(Int)
        /// End the app now. The daemon goes on.
        case quit
    }

    public private(set) var link = Link.starting
    /// Dropped with the connection, never kept: an old "server only" could be wrong by now.
    public private(set) var state: DaemonState?
    public private(set) var screen = Screen.hosts
    /// What went wrong with the last click, until the next one.
    public internal(set) var notice: Notice?
    /// The title of the sample on screen. While there is one, nothing is sent.
    public private(set) var sample: String?

    /// What the user has set on the page of a host. Tab and filter fields change it directly.
    public var page = HostDetail.Input()
    public var hostFilter = ""
    public var tunnelFilter = ""

    public private(set) var isShown = false
    /// The host the daemon was last told about.
    private var toldHost: HostId?
    private var pending: [ActionId: DaemonAction] = [:]

    // The windows, see `AppWindow`.
    var logins: [ActionId: Login] = [:]
    var loginCount = 0
    var questionCount = 0
    /// Their windows were closed, and the reply has not come yet.
    var closedLogins: Set<ActionId> = []
    var keyChange: ShownKeyChange?
    var quitStep: QuitStep?
    var quitAttempt = 0
    /// The question that belongs to the sample.
    var samplePrompt: Prompt?

    public init() {}

    private var clientId: ClientId? {
        if sample != nil { return SampleData.clientId }
        guard case .connected(let id) = link else { return nil }
        return id
    }

    // MARK: what to draw

    /// In place of every screen while there is no state.
    public var message: Message? {
        state == nil ? link.message : nil
    }

    public var menuBar: MenuBarItem {
        guard let state else { return MenuBarItem(link) }
        let item = MenuBarItem(state, clientId: clientId)
        return sample == nil ? item : MenuBarItem(item.status, "sample data")
    }

    public var hostList: HostList? {
        state.map { HostList($0, clientId: clientId, filter: hostFilter) }
    }

    public var hostDetail: HostDetail? {
        guard let state, case .host(let id) = screen else { return nil }
        return HostDetail(
            id, in: state, clientId: clientId, input: page, hasLoginWindow: hasLogin(id))
    }

    /// For "Scanned 8 s ago", in Unix seconds. The samples have a clock of their own.
    public func now(_ clock: Date) -> Int {
        sample == nil ? Int(clock.timeIntervalSince1970) : SampleData.now
    }

    public var tunnelList: TunnelList? {
        guard let state, case .tunnels(let host) = screen else { return nil }
        return TunnelList(
            state, host: host, filter: tunnelFilter, accepted: page.accepted, form: page.form)
    }

    // MARK: what happens

    public mutating func handle(_ event: DaemonClient.Event) -> [Effect] {
        guard sample == nil else { return [] }
        switch event {
        case .link(let link):
            self.link = link
            dropState()
        case .state(let state):
            self.state = state
            if case .host(let id) = screen, state.host(id) == nil { go(to: .hosts) }
            updateKeyChange()
        case .prompt(let prompt):
            return asked(prompt) + tellShownHost()
        case .reply(let id, let outcome):
            closedLogins.remove(id)
            let action = pending.removeValue(forKey: id)
            let effects = loginEnded(id, outcome, action)
            guard let action else { return effects + tellShownHost() }
            if action == .stopAll { return stoppedAll(outcome) }
            if let host = keyChange?.host, action == .connect(host) { keyChange?.wasTried = true }
            updateKeyChange()
            if case .failed(let error, let text) = outcome { failed(error, text, action) }
            return effects + tellShownHost()
        }
        return tellShownHost()
    }

    /// After the effect `send`. Without an id there was no connection.
    public mutating func sent(_ action: DaemonAction, id: ActionId?) {
        guard let id else {
            if action == .stopAll, quitStep == .stopping {
                quitStep = .failed(.connectionLost)
            } else {
                notice = .connectionLost
            }
            return
        }
        pending[id] = action
    }

    public mutating func popover(isShown: Bool) -> [Effect] {
        self.isShown = isShown
        return tellShownHost()
    }

    /// With something in the field that is no port number, the form stays and says so.
    public mutating func confirmForm() -> [Effect] {
        guard let form = page.form else { return [] }
        guard let action = form.action(typed: page.typed) else {
            page.formProblem = PortForm.wrongPort
            return []
        }
        page.form = nil
        return perform(.send(action))
    }

    /// The same for the two fields of `ByNumber`.
    public mutating func forwardByNumber() -> [Effect] {
        guard case .byNumber(let numbers) = hostDetail?.body else { return [] }
        guard
            let action = numbers.action(serverPort: page.serverPort, localPort: page.localPort)
        else {
            page.numberProblem = PortForm.wrongPort
            return []
        }
        page.serverPort = ""
        page.localPort = ""
        return perform(.send(action))
    }

    public mutating func cancelForm() { page.form = nil }

    public mutating func perform(_ command: Command) -> [Effect] {
        notice = nil
        switch command {
        case .send(let action):
            guard sample == nil else {
                notice = .sampleOnly
                keyChange = nil
                return []
            }
            return isPending(action) ? [] : [.send(action)]
        case .ask(let form): page.form = form
        case .copy(let text):
            if keyChange?.change.removeCommand == text { keyChange?.isCopied = true }
            return [.copy(text)]
        case .openInBrowser(let url): return sample == nil ? [.openInBrowser(url)] : []
        case .showHosts: go(to: .hosts)
        case .showTunnels(let host): go(to: .tunnels(host))
        case .showHost(let id):
            go(to: .host(id))
            // Picking a host connects it. One that failed waits for "Try Again".
            guard sample == nil, state?.host(id)?.connection == .notConnected else { break }
            return tellShownHost() + (isPending(.connect(id)) ? [] : [.send(.connect(id))])
        case .showSystemPorts(let shows): page.showsSystemPorts = shows
        case .clearFilter:
            switch screen {
            case .hosts: hostFilter = ""
            case .host: page.filter = ""
            case .tunnels: tunnelFilter = ""
            }
        case .acceptProgram(let change): page.accepted.insert(change)
        case .tryAgain:
            guard sample == nil else { break }
            link = .starting
            return [.connectAgain]
        case .dismissNotice: break
        case .addHost: return [.addHost]
        case .openNetworkSettings: return [.openNetworkSettings]
        case .showLogin(let host): return showLogin(host)
        case .showKeyChange(let host): return showKeyChange(host)
        case .trustHostKey(let login): return trustHostKey(login)
        case .tryLoginAgain(let login): return tryLoginAgain(login)
        case .close(let window): return close(window)
        case .stopAndQuit: return stopAndQuit()
        case .quitNow: return [.quit]
        }
        return tellShownHost()
    }

    /// Close the client first: with sample data there is no daemon. With a prompt its window
    /// opens, and says why when the login has failed in this state.
    public mutating func show(
        _ state: DaemonState, sample: String, prompt: Prompt? = nil
    ) -> [Effect] {
        startOver()
        self.state = state
        self.sample = sample
        samplePrompt = prompt
        guard let prompt else { return [] }
        let effects = asked(prompt)
        guard case .failed(let reason, let text) = state.host(prompt.hostId)?.connection else {
            return effects
        }
        return loginEnded(
            prompt.actionId, .failed(.notConnected(reason), sshText: text),
            .connect(prompt.hostId))
    }

    /// Then connect again.
    public mutating func leaveSample() { startOver() }

    // MARK: inside

    private mutating func startOver() {
        var new = PopoverModel()
        new.isShown = isShown
        // Numbers that are never used twice.
        new.loginCount = loginCount
        new.questionCount = questionCount
        new.quitAttempt = quitAttempt
        self = new
    }

    /// The second click of a double click. The daemon would refuse it because of the first.
    func isPending(_ action: DaemonAction) -> Bool {
        pending.values.contains(action)
    }

    private mutating func go(to screen: Screen) {
        self.screen = screen
        let accepted = page.accepted
        page = HostDetail.Input()
        page.accepted = accepted
        tunnelFilter = ""
    }

    private mutating func dropState() {
        state = nil
        logins = [:]
        closedLogins = []
        keyChange = nil
        if quitStep == .stopping { quitStep = .failed(.connectionLost) }
        toldHost = nil
        page.form = nil
        // They get no reply any more.
        if !pending.isEmpty { notice = .connectionLost }
        pending = [:]
    }

    /// The daemon keeps the host on screen connected and scanned.
    private mutating func tellShownHost() -> [Effect] {
        guard sample == nil, state != nil else { return [] }
        var shown: HostId?
        if isShown, case .host(let id) = screen { shown = id }
        guard shown != toldHost else { return [] }
        toldHost = shown
        return [.send(.showHost(shown))]
    }

    private mutating func failed(_ error: ActionError, _ text: [String], _ action: DaemonAction) {
        guard let state else { return }
        // It fails when a host leaves the list at that moment, and the state shows that.
        if case .showHost = action { return }
        if let form = PortForm(error, to: action, in: state) {
            // Never in place of a form the user is typing in, or out of sight.
            if page.form == nil, isOnScreen(form) {
                page.form = form
            } else {
                notice = Notice(form.text)
            }
            return
        }
        notice = Notice(error, sshText: text, to: action, in: state) ?? notice
    }

    private func isOnScreen(_ form: PortForm) -> Bool {
        switch form.place {
        case .serverPort(let host, _): screen == .host(host) && page.side == .server
        case .localPort(let host, _): screen == .host(host) && page.side == .thisMac
        case .tunnel: false
        }
    }
}
