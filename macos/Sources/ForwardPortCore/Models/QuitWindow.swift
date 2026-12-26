/// How far a Quit with active tunnels has come.
enum QuitStep: Equatable, Sendable {
    case asking
    /// Waiting for the reply to `stop_all`.
    case stopping
    case failed(QuitFailure)
}

enum QuitFailure: Equatable, Sendable {
    case noAnswer
    case connectionLost
    case refused(Notice?)
    /// The reply said done, but the list says something else.
    case stillActive
}

/// The question before a Quit, and what came of it.
public struct QuitWindow: Equatable, Sendable {
    public let title: String
    /// Ports that are open to anyone, each with a warning sign.
    public private(set) var warnings: [String] = []
    public let text: String
    public private(set) var sshText: [String] = []
    public private(set) var isBusy = false
    public let choices: [Choice]

    static let onlySamples =
        "Forward Port does not see your real tunnels while it shows sample data."

    private static func cancel(isDefault: Bool = false) -> Choice {
        Choice("Cancel", .close(.quit), isDefault: isDefault)
    }

    init(_ step: QuitStep, _ state: DaemonState?, isSample: Bool) {
        let active = state?.tunnels.filter(\.isActive) ?? []
        if let state { warnings = Self.warnings(active, in: state) }

        switch step {
        case .stopping:
            title =
                active.isEmpty
                ? "Stopping your tunnels" : "Stopping \(count(active.count, "tunnel"))"
            text = "Forward Port quits as soon as they have stopped."
            isBusy = true
            choices = [Choice("Do Not Quit", .close(.quit))]

        case .asking where isSample && active.isEmpty:
            title = "Quit Forward Port?"
            text = "\(Self.onlySamples) Those that are active keep running after you quit."
            choices = [Self.cancel(isDefault: true), Choice("Quit Anyway", .quitNow)]

        case .asking where state == nil:
            title = "Quit Forward Port?"
            text =
                "Forward Port cannot see your tunnels right now, so it cannot stop them. Ports "
                + "may stay open after you quit, and no menu bar icon shows them."
            choices = [Self.cancel(isDefault: true), Choice("Quit Anyway", .quitNow)]

        case .asking where active.isEmpty, .failed where state != nil && active.isEmpty:
            title = "Quit Forward Port?"
            text = "No tunnel is active any more."
            choices = [Self.cancel(), Choice("Quit", .quitNow, isDefault: true)]

        case .asking:
            title = "Quit Forward Port with \(count(active.count, "active tunnel"))?"
            let them = active.count == 1 ? "it" : "them"
            text =
                Self.hosts(active, in: state)
                + " If you keep \(them) running, no menu bar icon shows \(them). The terminal "
                + "version still does." + (isSample ? " \(Self.onlySamples)" : "")
            choices = [
                Self.cancel(), Choice("Keep Running", .quitNow),
                Choice("Stop Tunnels and Quit", .stopAndQuit, isDefault: true),
            ]

        case .failed(let failure):
            title = "Ports may still be open"
            let why: String
            switch failure {
            case .noAnswer:
                why =
                    "The background program did not say within \(PopoverModel.quitSeconds) seconds "
                    + "that your tunnels have stopped."
            case .connectionLost:
                why =
                    "The connection to the background program ended before it said that your "
                    + "tunnels have stopped."
            case .refused(let notice):
                why = "Your tunnels were not all stopped." + (notice.map { " \($0.text)" } ?? "")
                sshText = notice?.sshText ?? []
            case .stillActive:
                why = "\(count(active.count, "tunnel")) did not stop, or started again."
            }
            text = "\(why) So Forward Port has not quit."
            // Without a connection there is nobody to ask again.
            choices =
                [Self.cancel(isDefault: state == nil), Choice("Quit Anyway", .quitNow)]
                + (state == nil
                    ? [] : [Choice("Try Again", .stopAndQuit, isDefault: true)])
        }
    }

    /// Never less than the worst case: a port that no scan has told about may be open too.
    private static func warnings(_ tunnels: [Tunnel], in state: DaemonState) -> [String] {
        let open =
            tunnels.filter { $0.whoCanConnect == .anyone }
            + tunnels.filter { $0.whoCanConnect == .notConfirmed }
        let limit = 3
        let named = open.prefix(limit).map { tunnel in
            let host = state.host(tunnel.hostId)?.name.isolated ?? "the server"
            let isOpen = tunnel.whoCanConnect == .anyone ? "is" : "may be"
            return "Port \(tunnel.serverPort) on \(host) \(isOpen) open to anyone who can reach it."
        }
        let left = open.count - named.count
        return left == 0
            ? named : named + ["\(count(left, "more port")) may be open to anyone too."]
    }

    /// "3 tunnels go to atlas-staging and 1 to pine-metrics."
    private static func hosts(_ tunnels: [Tunnel], in state: DaemonState?) -> String {
        var order: [HostId] = []
        var numbers: [HostId: Int] = [:]
        for tunnel in tunnels {
            if numbers[tunnel.hostId] == nil { order.append(tunnel.hostId) }
            numbers[tunnel.hostId, default: 0] += 1
        }
        let limit = 3
        var parts = order.prefix(limit).map { id in
            (numbers[id] ?? 0, state?.host(id)?.name.isolated ?? "a server")
        }
        let others = order.dropFirst(limit).reduce(0) { $0 + (numbers[$1] ?? 0) }
        if others > 0 { parts.append((others, "other hosts")) }
        let words = parts.enumerated().map { index, part in
            index == 0
                ? "\(count(part.0, "tunnel")) \(part.0 == 1 ? "goes" : "go") to \(part.1)"
                : "\(part.0) to \(part.1)"
        }
        guard words.count > 1, let last = words.last else { return words.joined() + "." }
        return words.dropLast().joined(separator: ", ") + " and \(last)."
    }
}

extension PopoverModel {
    /// How long a Quit waits for the reply to `stop_all`.
    public static let quitSeconds = 10

    public var quitWindow: QuitWindow? {
        quitStep.map { QuitWindow($0, state, isSample: sample != nil) }
    }

    /// The user's own Quit. Asks only when a tunnel is active, or when nobody can tell.
    public mutating func quit() -> [Effect] {
        if quitStep == nil {
            if sample == nil, let state, !state.tunnels.contains(where: \.isActive) {
                return [.quit]
            }
            quitStep = .asking
        }
        return [.bringToFront(.quit)]
    }

    mutating func stopAndQuit() -> [Effect] {
        guard sample == nil else {
            quitStep = nil
            notice = .sampleOnly
            return []
        }
        guard state != nil else {
            quitStep = .failed(.connectionLost)
            return []
        }
        quitStep = .stopping
        quitAttempt += 1
        // One that was not answered yet can still be.
        return (isPending(.stopAll) ? [] : [.send(.stopAll)]) + [.startQuitTimer(quitAttempt)]
    }

    /// `quitSeconds` after the effect `startQuitTimer`, with its number.
    public mutating func quitTimeIsUp(_ attempt: Int) {
        guard attempt == quitAttempt, quitStep == .stopping else { return }
        quitStep = .failed(.noAnswer)
    }

    /// The reply to `stop_all`. The state that shows its result came before it.
    mutating func stoppedAll(_ outcome: Outcome) -> [Effect] {
        switch outcome {
        case .done:
            // A Quit that was called off, or that has told the user already, stays so.
            guard quitStep == .stopping else { return [] }
            guard let state, !state.tunnels.contains(where: \.isActive) else {
                quitStep = .failed(.stillActive)
                return []
            }
            quitStep = nil
            return [.quit]
        case .failed(let error, let text):
            let why = state.flatMap { Notice(error, sshText: text, to: .stopAll, in: $0) }
            if quitStep == nil || quitStep == .asking {
                notice = why ?? Notice("Your tunnels were not all stopped.")
            } else {
                quitStep = .failed(.refused(why))
            }
            return []
        }
    }
}
