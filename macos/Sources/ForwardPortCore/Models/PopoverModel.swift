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
        case openNetworkSettings
        /// Ask macOS, then call `loginItemIs`.
        case readLoginItem
        /// Then call `loginItemChanged`.
        case changeLoginItem(Bool)
        case openLoginSettings
        /// Let the user pick a file, then call `keyFileChosen` with its path. Never open it.
        case chooseKeyFile
        /// Call `checkTimeIsUp` with this number after so many seconds.
        case startCheckTimer(Int, seconds: Double)
        /// A new window comes to the front by itself; this is for one that is open already.
        case bringToFront(AppWindow)
        /// Call `quitTimeIsUp` with this number after `quitSeconds`.
        case startQuitTimer(Int)
        /// Call `pauseIsOver` with this number after `pauseSeconds`.
        case startPause(Int)
        /// End the app now. The daemon goes on.
        case quit
    }

    private struct Shown: Equatable {
        var host: HostId?
        var list = false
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
    /// What the daemon was last told is on screen.
    private var told = Shown()
    private(set) var pending: [ActionId: DaemonAction] = [:]

    // The windows, see `AppWindow`.
    var logins: [ActionId: Login] = [:]
    var loginCount = 0
    var questionCount = 0
    /// Their windows were closed, and the reply has not come yet.
    var closedLogins: Set<ActionId> = []
    var keyChange: ShownKeyChange?
    var quitStep: QuitStep?
    var quitAttempt = 0
    var pauseCount = 0
    var settings: SettingsStep?
    var isAddingHost = false
    /// The fields of the Add Host window change it directly.
    public var newHost = NewHostInput()
    /// The question that belongs to the sample.
    var samplePrompt: Prompt?

    /// `nil` until macOS was asked.
    var loginItem: LoginItem?
    var checks = ConnectionChecks()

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
            id, in: state, clientId: clientId, input: page, hasLoginWindow: hasLogin(id),
            loginItem: loginItem)
    }

    /// On the list of hosts only, below it.
    public var addHost: Choice? {
        guard let state, screen == .hosts else { return nil }
        return HostList.addHost(state.hostsFileProblem)
    }

    /// For "Scanned 8 s ago", in Unix seconds. The samples have a clock of their own.
    public func now(_ clock: Date) -> Int {
        sample == nil ? Int(clock.timeIntervalSince1970) : SampleData.now
    }

    public var tunnelList: TunnelList? {
        guard let state, case .tunnels(let host) = screen else { return nil }
        return TunnelList(
            state, host: host, filter: tunnelFilter, accepted: page.accepted, form: page.form,
            loginItem: loginItem)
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
            if let why = page.form?.outdated(in: state) {
                page.form = nil
                notice = Notice(why)
            }
        case .prompt(let prompt):
            return asked(prompt) + tellShownHost()
        case .reply(let id, let outcome):
            closedLogins.remove(id)
            let action = pending.removeValue(forKey: id)
            let effects = loginEnded(id, outcome, action)
            guard let action else { return effects + tellShownHost() }
            if action == .stopAll { return stoppedAll(outcome) }
            updateKeyChange()
            switch outcome {
            case .done: done(action)
            case .failed(let error, let text): failed(error, text, action)
            }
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
                tell(.connectionLost, about: action)
            }
            return
        }
        // Here and not at the reply: the state with the next change arrives before it.
        if let shown = keyChange, action == .connect(shown.host) { keyChange?.tried = shown.change }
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
        let server = numbers.isExpose ? page.exposeServerPort : page.serverPort
        let local = numbers.isExpose ? page.exposeLocalPort : page.localPort
        guard let action = numbers.action(serverPort: server, localPort: local) else {
            page.numberProblem = PortForm.wrongPort
            return []
        }
        if numbers.isExpose {
            (page.exposeServerPort, page.exposeLocalPort) = ("", "")
        } else {
            (page.serverPort, page.localPort) = ("", "")
        }
        // Back to the list, where the result shows.
        page.typesPort = false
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
            // Picking a host connects it. One that failed waits for "Try Again", and one that
            // would open a port to anyone for the button that says so.
            guard sample == nil, state?.host(id)?.connection == .notConnected,
                state?.connectingOpensToAnyone(id, "Connecting") == nil
            else { break }
            return tellShownHost() + (isPending(.connect(id)) ? [] : [.send(.connect(id))])
        case .showSystemPorts(let shows): page.showsSystemPorts = shows
        case .showPortFields(let shows):
            page.typesPort = shows
            page.form = nil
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
        case .openNetworkSettings: return [.openNetworkSettings]
        case .openSettings: return openSettings()
        case .change(let action): return change(action)
        case .openAtLogin(let wanted): return openAtLogin(wanted)
        case .openLoginSettings: return [.openLoginSettings]
        case .addHost: return openAddHost()
        case .chooseKeyFile: return isAddingHost ? [.chooseKeyFile] : []
        case .sendNewHost: return sendNewHost()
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
        _ state: DaemonState, sample: String, prompt: Prompt? = nil,
        window: SampleData.Window? = nil
    ) -> [Effect] {
        startOver()
        self.state = state
        self.sample = sample
        samplePrompt = prompt
        loginItem = .on
        switch window {
        case .settings(let item):
            loginItem = item
            return openSettings()
        case .addHost(let input):
            let effects = openAddHost()
            newHost = input
            return effects
        case nil: break
        }
        guard let prompt else { return [] }
        let effects = asked(prompt)
        guard case .failed(let reason, let text) = state.host(prompt.hostId)?.connection else {
            return effects
        }
        return loginEnded(
            prompt.actionId, .failed(.notConnected(reason), sshText: text),
            .connect(prompt.hostId))
    }

    /// Then connect again, and ask macOS about the login item.
    public mutating func leaveSample() { startOver() }

    // MARK: inside

    private mutating func startOver() {
        var new = PopoverModel()
        new.isShown = isShown
        // Numbers that are never used twice.
        new.loginCount = loginCount
        new.questionCount = questionCount
        new.pauseCount = pauseCount
        new.quitAttempt = quitAttempt
        // It has seen the first report of the network, which never comes again.
        new.checks = checks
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
        told = Shown()
        page.form = nil
        // They get no reply any more.
        let lost = pending.values
        pending = [:]
        for action in lost { tell(.connectionLost, about: action) }
    }

    /// In the window that the action came from, or in the popover when that window is closed.
    private mutating func tell(_ problem: Notice, about action: DaemonAction) {
        guard action.isFromUser else { return }
        if let index = settings?.asked.firstIndex(of: action) {
            settings?.asked.remove(at: index)
            settings?.problem = problem
        } else if isAddingHost, let host = newHost.sent, action == .addHost(host) {
            newHost.sent = nil
            newHost.problem = problem
        } else {
            notice = problem
        }
    }

    private mutating func done(_ action: DaemonAction) {
        settings?.asked.removeAll { $0 == action }
        // Another host may be in the window by now.
        if let host = newHost.sent, action == .addHost(host) {
            newHost.sent = nil
            isAddingHost = false
        }
    }

    /// The daemon keeps the host on screen connected and scanned.
    private mutating func tellShownHost() -> [Effect] {
        guard sample == nil, state != nil else { return [] }
        var shown = Shown()
        if isShown {
            if case .host(let id) = screen { shown.host = id }
            shown.list = screen == .hosts
        }
        guard shown != told else { return [] }
        told = shown
        return [.send(.showHost(shown.host, showsList: shown.list))]
    }

    private mutating func failed(_ error: ActionError, _ text: [String], _ action: DaemonAction) {
        guard let state else { return }
        if let form = PortForm(error, to: action, in: state) {
            // Never in place of a form the user is typing in, or out of sight.
            if page.form == nil, isOnScreen(form) {
                page.form = form
            } else {
                notice = Notice(form.text)
            }
            return
        }
        let problem = Notice(error, sshText: text, to: action, in: state)
        switch action {
        // No list shows what became of these.
        case .addHost, .changeSettings:
            tell(problem ?? Notice("That did not work.", sshText: text), about: action)
        default: if let problem { tell(problem, about: action) }
        }
    }

    private func isOnScreen(_ form: PortForm) -> Bool {
        switch form.place {
        case .serverPort(let host, _): screen == .host(host) && page.side == .server
        case .localPort(let host, _): screen == .host(host) && page.side == .thisMac
        case .tunnel: false
        }
    }
}

extension DaemonAction {
    /// False for what the app tells the daemon by itself. Nobody has asked for it, so nobody
    /// hears that it failed.
    fileprivate var isFromUser: Bool {
        switch self {
        case .showHost, .checkConnections, .reportEnvironment: false
        default: true
        }
    }
}
