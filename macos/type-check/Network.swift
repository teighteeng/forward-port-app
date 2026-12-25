// Stand-in for Apple's Network, see run.sh. Only what the app uses, with the signatures from
// developer.apple.com/documentation/network, looked up on 2026-12-25.

@_exported import Dispatch

public struct NWPath: Sendable {}

public final class NWPathMonitor: @unchecked Sendable {
    public init() {}
    @preconcurrency public final var pathUpdateHandler: (@Sendable (NWPath) -> Void)?
    public final func start(queue: DispatchQueue) {}
    public final func cancel() {}
}
