/// A click on the menu bar icon can close the popover when the button goes down and ask to
/// open it again when the button comes up. This tells that click from a new one.
public struct ReopenGuard: Sendable {
    static let pause = 0.3

    private var closedAt: Double?

    public init() {}

    /// `time` is in seconds, from any clock that never goes back.
    public mutating func closed(at time: Double) {
        closedAt = time
    }

    public func allowsOpening(at time: Double) -> Bool {
        guard let closedAt else { return true }
        return time - closedAt >= Self.pause
    }
}
