import Foundation

/// What the user types to add a host. It stays until the daemon has said "done", or the user
/// closes the window.
public struct NewHostInput: Equatable, Sendable {
    // A text field may write the same text again when Return ends the editing. That must not
    // take away the message that Return has just brought.
    public var name = "" { didSet { if name != oldValue { changed(.name) } } }
    public var address = "" { didSet { if address != oldValue { changed(.address) } } }
    public var port = "22" { didSet { if port != oldValue { changed(.port) } } }
    public var user = "" { didSet { if user != oldValue { changed(.user) } } }
    public var keyFile = "" { didSet { if keyFile != oldValue { changed(.keyFile) } } }
    /// The name of another host.
    public var jumpHost: String? { didSet { if jumpHost != oldValue { changed(.jumpHost) } } }

    var problem: Notice?
    /// On its way to the daemon.
    var sent: NewHost?

    init() {}

    private mutating func changed(_ field: HostField) {
        if problem?.field == field { problem = nil }
    }

    /// Whether the rest is right is for the daemon to say. `nil` without a port number.
    fileprivate var host: NewHost? {
        guard let port = PortForm.port(port) else { return nil }
        func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .whitespaces) }
        return NewHost(
            name: trimmed(name), address: trimmed(address), port: port, user: trimmed(user),
            keyFile: keyFile.isBlank ? nil : trimmed(keyFile), jumpHost: jumpHost)
    }
}

/// The window that adds a host by hand.
public struct AddHostWindow: Equatable, Sendable {
    public struct JumpHost: Equatable, Sendable, Identifiable {
        public let name: String?
        public let title: String

        public var id: String? { name }
    }

    public static let title = "Add a host"
    public static let text =
        "It is saved in Forward Port only. Your ~/.ssh/config is not changed. To connect, pick "
        + "the host from the list."
    public static let name = "Name in the list"
    public static let address = "Address"
    public static let port = "Port"
    public static let user = "User"
    public static let keyFile = "Key file (optional)"
    public static let keyFileHint = "Your usual keys"
    public static let keyFileChoice = Choice(
        "Choose…", label: "Choose the key file", .chooseKeyFile)
    public static let jumpHost = "Connect through (optional)"
    public static let waiting = "Adding…"

    /// Every host that is there, and none.
    public let jumpHosts: [JumpHost]
    /// Nothing can be typed until the reply is there.
    public let isWaiting: Bool
    /// About no field in particular.
    public let problem: Notice?
    public let choices: [Choice]
    private let fieldProblem: Notice?

    init(_ input: NewHostInput, _ state: DaemonState?) {
        var names = state?.hosts.map(\.name) ?? []
        // Its host has left the list. The daemon says so if it is still picked then.
        if let picked = input.jumpHost, !names.contains(picked) { names.append(picked) }
        jumpHosts =
            [JumpHost(name: nil, title: "None")] + names.map { JumpHost(name: $0, title: $0) }
        isWaiting = input.sent != nil
        let hasField = input.problem?.field.map { $0 != .scanEverySeconds } ?? false
        let hostsProblem = state?.hostsFileProblem
        problem = hostsProblem.map { Notice($0.hostsSentence) } ?? (hasField ? nil : input.problem)
        fieldProblem = hasField ? input.problem : nil
        choices = [
            Choice("Cancel", .close(.addHost)),
            // The reason is the problem above.
            Choice(
                "Add Host", .sendNewHost, isDefault: true,
                isEnabled: input.sent == nil && hostsProblem == nil),
        ]
    }

    /// Below that field.
    public func problem(_ field: HostField) -> String? {
        fieldProblem?.field == field ? fieldProblem?.text : nil
    }
}

extension PopoverModel {
    public var addHostWindow: AddHostWindow? {
        isAddingHost ? AddHostWindow(newHost, state) : nil
    }

    mutating func openAddHost() -> [Effect] {
        if !isAddingHost {
            newHost = NewHostInput()
            isAddingHost = true
        }
        return [.bringToFront(.addHost)]
    }

    /// Only the path: nobody here opens the file.
    public mutating func keyFileChosen(_ path: String) {
        guard isAddingHost, newHost.sent == nil else { return }
        newHost.keyFile = path
    }

    mutating func sendNewHost() -> [Effect] {
        guard isAddingHost, newHost.sent == nil, state?.hostsFileProblem == nil else { return [] }
        newHost.problem = nil
        guard let host = newHost.host else {
            newHost.problem = Notice(PortForm.wrongPort, field: .port)
            return []
        }
        guard sample == nil else {
            newHost.problem = .sampleOnly
            return []
        }
        newHost.sent = host
        // The same one can still be on its way from a window that was closed.
        return isPending(.addHost(host)) ? [] : [.send(.addHost(host))]
    }
}
