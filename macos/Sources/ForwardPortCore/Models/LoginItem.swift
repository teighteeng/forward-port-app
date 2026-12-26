/// Whether this app opens at login, as macOS itself says it. The app reads it again each time a
/// screen that needs it comes up, and saves it nowhere.
public enum LoginItem: Equatable, Sendable {
    case on, off
    /// Turned on here, but macOS waits for the user's yes, or has their no.
    case needsApproval

    /// "2 tunnels here are set to start at login", for as long as they will not
    /// start with the login itself. On the screens
    /// where the user sets that for a tunnel.
    func hint(_ tunnels: [Tunnel]) -> Banner? {
        let number = tunnels.filter(\.startAtLogin).count
        guard self != .on, number > 0 else { return nil }
        let start =
            "\(count(number, "tunnel")) here \(number == 1 ? "is" : "are") set to start at login. "
        let they = number == 1 ? "it starts" : "they start"
        return self == .off
            ? Banner(
                start + "Forward Port does not open at login, so \(they) when you first open it "
                    + "after a restart.",
                Choice("Open Forward Port at Login", .openAtLogin(true)))
            : Banner(
                start + "macOS does not let Forward Port open at login, so \(they) when you first "
                    + "open Forward Port after a restart.", Self.systemSettings)
    }

    static let systemSettings = Choice("Open System Settings", .openLoginSettings)

    static func failed(_ wanted: Bool, code: Int?) -> Notice {
        let error = code.map { " (error \($0))" } ?? ""
        return Notice(
            "macOS did not \(wanted ? "let Forward Port open" : "stop opening Forward Port") at "
                + "login\(error). Look under Login Items in System Settings.")
    }
}

extension PopoverModel {
    /// What macOS says now. The samples have an answer of their own.
    public mutating func loginItemIs(_ item: LoginItem) {
        guard sample == nil else { return }
        // Changed in System Settings meanwhile, so the last try is out of date.
        if item != loginItem { settings?.loginProblem = nil }
        loginItem = item
    }

    /// After the effect `changeLoginItem`: what macOS says now, and its error if it gave one. An
    /// error can also mean that nothing was left to do, so what it says now counts.
    public mutating func loginItemChanged(to wanted: Bool, now item: LoginItem, error: Int?) {
        guard sample == nil else { return }
        loginItemIs(item)
        switch (wanted, item) {
        case (true, .on), (true, .needsApproval), (false, .off): break
        default: tellLoginItem(LoginItem.failed(wanted, code: error))
        }
    }

    mutating func openAtLogin(_ wanted: Bool) -> [Effect] {
        settings?.loginProblem = nil
        guard sample == nil else {
            tellLoginItem(.sampleOnly)
            return []
        }
        return [.changeLoginItem(wanted)]
    }

    /// Both the settings and the popover can ask for it.
    private mutating func tellLoginItem(_ problem: Notice) {
        settings?.loginProblem = problem
        if settings == nil || isShown { notice = problem }
    }
}
