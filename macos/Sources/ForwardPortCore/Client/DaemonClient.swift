import Foundation

/// How the app stands with the daemon.
public enum Link: Equatable, Sendable {
    case starting
    /// This app is newer. The daemon ends for it once a login that is open has ended.
    case waitingToTakeOver
    /// The state follows.
    case connected(ClientId)
    /// The connection ended, and the client tries again by itself.
    case reconnecting(LinkEnd)
    /// The client has stopped. Trying again needs the user.
    case updateNeeded(UpdateNeeded)
    case failed(LinkFailure)
}

public enum LinkEnd: Equatable, Sendable {
    case lost
    /// A newer build takes over, and the other client starts it.
    case handover
}

public enum UpdateNeeded: Equatable, Sendable {
    case appIsOlder
    case daemonIsOlder
    /// The protocol number fits, but one side could not read a message.
    case unreadable
}

public enum LinkFailure: Equatable, Sendable {
    /// With the system's error number.
    case cannotStart(code: Int32)
    /// With what the daemon wrote.
    case didNotStart(String)
    case noAnswer
    case cannotConnect(code: Int32)
    /// It starts, but every connection ends soon after.
    case keepsEnding
    case stateTooLong
}

/// The app's connection to the daemon, which it starts when none runs. One object is one run:
/// it reconnects by itself until it reports `updateNeeded` or `failed`; to try again after
/// that, make a new one.
public final class DaemonClient: @unchecked Sendable {
    public enum Event: Equatable, Sendable {
        case link(Link)
        case state(DaemonState)
        case reply(ActionId, Outcome)
        case prompt(Prompt)
    }

    struct Limits: Sendable {
        /// For a daemon to start, or to come back after a handover.
        var start: TimeInterval = 10
        /// For a running daemon to answer a `hello`.
        var welcome: TimeInterval = 5
        /// A connection that ends sooner counts as failed, and so many in a row are enough.
        var short: TimeInterval = 10
        var shortInARow = 3
        var pause: TimeInterval = 0.05
    }

    /// Ends after `close`, `updateNeeded` and `failed`.
    public let events: AsyncStream<Event>

    private let socketPath: String
    private let build: UInt64
    private let environment: [String: String]
    private let start: @Sendable () throws -> StartedDaemon
    private let limits: Limits
    private let output: AsyncStream<Event>.Continuation
    /// Writing can wait for the daemon, so it never happens on the caller's thread.
    private let writer = DispatchQueue(label: "daemon-writer")

    private let lock = NSLock()
    // Guarded by `lock`.
    private var opened = false
    private var closed = false
    private var socket: LineSocket?
    private var accepted = false
    private var lastAction = 0

    /// `build` is the app's own build number, `environment` what macOS gave to the app.
    public convenience init(place: DaemonPlace, build: UInt64, environment: [String: String]) {
        self.init(socketPath: place.socket, build: build, environment: environment) {
            try DaemonStarter.startDaemon(at: place, environment: environment)
        }
    }

    init(
        socketPath: String, build: UInt64, environment: [String: String],
        limits: Limits = Limits(), start: @escaping @Sendable () throws -> StartedDaemon
    ) {
        self.socketPath = socketPath
        self.build = build
        self.environment = environment
        self.limits = limits
        self.start = start
        (events, output) = AsyncStream.makeStream()
    }

    deinit { close() }

    /// Connects, and starts the daemon if none runs.
    public func open() {
        let first = lock.withLock {
            defer { opened = true }
            return !opened && !closed
        }
        guard first else { return }
        let run = Run(self)
        Thread.detachNewThread { run.loop() }
    }

    /// Leaves the daemon alone. A login that is open for this app is cancelled by the daemon.
    public func close() {
        lock.withLock {
            closed = true
            accepted = false
            socket?.shutDown()
        }
        output.finish()
    }

    /// The reply has the id this returns; `nil` when there is no connection.
    @discardableResult
    public func send(_ action: DaemonAction) -> ActionId? {
        lock.withLock { accepted ? post(action) : nil }
    }

    /// An answer to a prompt that is closed is ignored by the daemon.
    public func answer(_ prompt: PromptId, _ answer: Answer) {
        lock.withLock { if accepted { post(.answer(promptId: prompt, answer)) } }
    }

    // MARK: with the lock held

    private func post(_ action: DaemonAction) -> ActionId {
        lastAction += 1
        let id = ActionId(rawValue: "a\(lastAction)")
        post(.action(id: id, action))
        return id
    }

    private func post(_ message: ClientMessage) {
        guard let socket else { return }
        writer.async {
            // The reading thread notices the end and reports it.
            guard let line = try? Wire.line(message), socket.write(line) else {
                return socket.shutDown()
            }
        }
    }

    // MARK: for the thread

    fileprivate var isClosed: Bool { lock.withLock { closed } }

    /// Nothing comes after `close`.
    fileprivate func report(_ event: Event) {
        output.yield(event)
    }

    /// False when the client was closed meanwhile.
    fileprivate func use(_ new: LineSocket) -> Bool {
        lock.withLock {
            guard !closed else { return false }
            socket = new
            accepted = false
            post(.hello(Hello(build: build)))
            return true
        }
    }

    fileprivate func accept(_ welcome: Welcome) {
        lock.withLock {
            guard !closed else { return }
            accepted = true
            // For when the login shell gives none that work.
            _ = post(
                .reportEnvironment(
                    path: environment["PATH"], sshAuthSock: environment["SSH_AUTH_SOCK"]))
        }
        report(.link(.connected(welcome.clientId)))
    }

    fileprivate func leave() {
        lock.withLock {
            socket?.shutDown()
            socket = nil
            accepted = false
        }
    }

    /// The thread's part. It holds the client weakly between two tries, never while it waits
    /// for a message: `close` ends that wait.
    private final class Run: @unchecked Sendable {
        private let socketPath: String
        private let limits: Limits
        private let start: @Sendable () throws -> StartedDaemon
        private let output: AsyncStream<Event>.Continuation
        private weak var client: DaemonClient?

        /// What came of one try to connect.
        private enum Greeting {
            case accepted(LineSocket)
            /// The daemon ends for this app, which starts the next one.
            case handingOver
            /// The daemon ends for another client, which starts the next one.
            case handoverToOther
            case noDaemon
            case stop(Link)
        }

        private enum End {
            case again(LinkEnd)
            case stop(Link)
        }

        init(_ client: DaemonClient) {
            self.client = client
            socketPath = client.socketPath
            limits = client.limits
            start = client.start
            output = client.output
        }

        private var isClosed: Bool { client?.isClosed ?? true }

        private var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

        func loop() {
            defer { output.finish() }
            output.yield(.link(.starting))
            var mayStart = true
            var shortInARow = 0
            while !isClosed {
                switch connect(mayStart: mayStart) {
                case .failure(let stop):
                    client?.leave()
                    output.yield(.link(stop.link))
                    return
                case .success(let socket):
                    let since = now
                    let end = read(socket)
                    client?.leave()
                    if isClosed { return }
                    switch end {
                    case .stop(let link):
                        output.yield(.link(link))
                        return
                    case .again(let why):
                        output.yield(.link(.reconnecting(why)))
                        mayStart = why != .handover
                        let short = why == .lost && now - since < limits.short
                        shortInARow = short ? shortInARow + 1 : 0
                        if shortInARow >= limits.shortInARow {
                            output.yield(.link(.failed(.keepsEnding)))
                            return
                        }
                    }
                }
            }
        }

        private struct Stop: Error { let link: Link }

        private func connect(mayStart: Bool) -> Result<LineSocket, Stop> {
            var mayStart = mayStart
            var tookOver = false
            var daemon: StartedDaemon?
            var deadline = now + limits.start
            while !isClosed {
                switch greet() {
                case .accepted(let socket): return .success(socket)
                case .stop(let link): return .failure(Stop(link: link))
                case .handingOver:
                    // Again after our own start: the program in the app is older than the app.
                    if tookOver { return .failure(Stop(link: .updateNeeded(.daemonIsOlder))) }
                    (tookOver, mayStart, daemon) = (true, true, nil)
                    deadline = now + limits.start
                case .handoverToOther:
                    mayStart = false
                    deadline = now + limits.start
                case .noDaemon:
                    guard mayStart else { break }
                    if let end = daemon?.end {
                        guard end.succeeded else {
                            return .failure(Stop(link: .failed(.didNotStart(end.errors))))
                        }
                        // Another daemon was faster, and that one is gone again too.
                        daemon = nil
                    }
                    guard daemon == nil else { break }
                    do {
                        daemon = try start()
                    } catch {
                        let code = (error as? StartError)?.code ?? 0
                        return .failure(Stop(link: .failed(.cannotStart(code: code))))
                    }
                }
                if now > deadline { return .failure(Stop(link: .failed(.noAnswer))) }
                Thread.sleep(forTimeInterval: limits.pause)
            }
            return .failure(Stop(link: .starting))
        }

        private func greet() -> Greeting {
            let socket: LineSocket
            do {
                socket = try LineSocket(path: socketPath)
            } catch SocketError.failed(let code) {
                return .stop(.failed(.cannotConnect(code: code)))
            } catch {
                return .noDaemon
            }
            guard client?.use(socket) == true else { return .noDaemon }
            var timeout: TimeInterval? = limits.welcome
            while true {
                let message: DaemonMessage
                do {
                    guard let line = try socket.readLine(timeout: timeout) else {
                        return .noDaemon  // it ended just now
                    }
                    message = try Wire.read(line)
                } catch SocketError.timedOut {
                    return .stop(.failed(.noAnswer))
                } catch SocketError.failed(let code) {
                    return .stop(.failed(.cannotConnect(code: code)))
                } catch {
                    return .stop(.updateNeeded(.unreadable))
                }
                switch message {
                case .welcome(let welcome):
                    switch welcome.verdict {
                    case .accepted:
                        client?.accept(welcome)
                        return .accepted(socket)
                    case .handingOver:
                        return .handingOver
                    case .handoverWaiting:
                        // For as long as the login takes.
                        timeout = nil
                        output.yield(.link(.waitingToTakeOver))
                    case .updateNeeded:
                        // A later protocol always has the higher number.
                        let older = welcome.protocol < Wire.protocolNumber
                        return .stop(.updateNeeded(older ? .daemonIsOlder : .appIsOlder))
                    }
                case .closing(let reason):
                    switch end(reason) {
                    case .again(.handover): return .handoverToOther
                    case .again(.lost): return .noDaemon
                    case .stop(let link): return .stop(link)
                    }
                case .state, .reply, .prompt:
                    return .stop(.updateNeeded(.unreadable))
                }
            }
        }

        private func read(_ socket: LineSocket) -> End {
            while true {
                do {
                    guard let line = try socket.readLine() else { return .again(.lost) }
                    switch try Wire.read(line) {
                    case .state(let state): output.yield(.state(state))
                    case .reply(let id, let outcome): output.yield(.reply(id, outcome))
                    case .prompt(let prompt): output.yield(.prompt(prompt))
                    case .closing(let reason): return end(reason)
                    case .welcome: return .stop(.updateNeeded(.unreadable))
                    }
                } catch {
                    // Never keep showing an old "server only".
                    return .stop(.updateNeeded(.unreadable))
                }
            }
        }

        private func end(_ reason: ClosingReason) -> End {
            switch reason {
            case .handover: .again(.handover)
            case .stopping: .again(.lost)
            // Sending the same again would only repeat it.
            case .badMessage, .lineTooLong: .stop(.updateNeeded(.unreadable))
            case .stateTooLong: .stop(.failed(.stateTooLong))
            }
        }
    }
}
