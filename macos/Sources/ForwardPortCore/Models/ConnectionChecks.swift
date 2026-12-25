/// Makes one `check_connections` out of the many reports that a wake or another network brings.
struct ConnectionChecks: Equatable, Sendable {
    /// How long to wait for more, in seconds. The network needs a moment after a wake.
    static let afterWake = 5.0
    static let afterNetwork = 2.0
    /// With a network that keeps changing, the daemon still hears of it.
    static let longest = 10.0

    private var knowsNetwork = false
    /// The reports so far, not sent yet.
    private var group: Group?
    private var number = 0

    private struct Group: Equatable, Sendable {
        let first: Double
        var end: Double
        var cause: CheckCause
    }

    struct Wait: Equatable, Sendable {
        let number: Int
        let seconds: Double
    }

    /// Times are in seconds, from any clock that never goes back. The first report only says what
    /// the network is.
    mutating func networkChanged(at time: Double) -> Wait? {
        defer { knowsNetwork = true }
        return knowsNetwork ? add(.networkChanged, Self.afterNetwork, at: time) : nil
    }

    mutating func wokeUp(at time: Double) -> Wait { add(.wokeUp, Self.afterWake, at: time) }

    private mutating func add(_ cause: CheckCause, _ pause: Double, at time: Double) -> Wait {
        var new = group ?? Group(first: time, end: time, cause: cause)
        new.end = min(max(new.end, time + pause), new.first + Self.longest)
        // A wake explains the change of the network, not the other way round.
        if cause == .wokeUp { new.cause = cause }
        group = new
        number += 1
        return Wait(number: number, seconds: max(0, new.end - time))
    }

    /// The cause to send, or `nil` when another wait has taken the place of this one.
    mutating func timeIsUp(_ number: Int) -> CheckCause? {
        guard number == self.number else { return nil }
        defer { group = nil }
        return group?.cause
    }
}

extension PopoverModel {
    /// Another network, or none. Call it for every report of the system, the first one too.
    public mutating func networkChanged(at time: Double) -> [Effect] {
        checks.networkChanged(at: time).map(wait) ?? []
    }

    public mutating func wokeUp(at time: Double) -> [Effect] { wait(checks.wokeUp(at: time)) }

    private func wait(_ wait: ConnectionChecks.Wait) -> [Effect] {
        [.startCheckTimer(wait.number, seconds: wait.seconds)]
    }

    /// After the effect `startCheckTimer`, with its number.
    public mutating func checkTimeIsUp(_ number: Int) -> [Effect] {
        // Without a state there is no daemon that could have a connection to check.
        guard let cause = checks.timeIsUp(number), sample == nil, state != nil else { return [] }
        return [.send(.checkConnections(cause))]
    }
}
