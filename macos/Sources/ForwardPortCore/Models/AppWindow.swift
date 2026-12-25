/// The windows next to the popover. `PopoverModel.windows` says which ones are open, and the
/// app opens and closes real ones until they match.
public enum AppWindow: Hashable, Sendable {
    /// One per login. The number is never used twice, so a new login never gets the window of
    /// an old one, with what was typed there.
    case login(Int)
    case keyChange
    case quit
    case settings
    case addHost

    /// The others have a heading of their own.
    public var showsTitleInBar: Bool { self == .settings }
}

/// A label and a value that the user compares or copies, such as a fingerprint.
public struct Fact: Equatable, Sendable {
    public let label: String
    public let value: String

    init(_ label: String, _ value: String) {
        self.label = label
        self.value = value
    }
}

extension PopoverModel {
    public var windows: Set<AppWindow> {
        var windows = Set(logins.values.map { AppWindow.login($0.id) })
        if keyChange != nil { windows.insert(.keyChange) }
        if quitStep != nil { windows.insert(.quit) }
        if settings != nil { windows.insert(.settings) }
        if isAddingHost { windows.insert(.addHost) }
        return windows
    }

    /// What VoiceOver and Mission Control call it. The window shows the same as its heading.
    public func title(of window: AppWindow) -> String? {
        switch window {
        case .login(let id): loginWindow(id)?.title
        case .keyChange: keyChangeWindow?.title
        case .quit: quitWindow?.title
        case .settings: SettingsWindow.title
        case .addHost: AddHostWindow.title
        }
    }

    /// Whether a window that opens by itself takes the keyboard from this one. Never from a
    /// window with a text field, whatever it is for: the user may be typing, and what is typed
    /// would go to another place, such as a password to the wrong server.
    public func givesUpKeyboard(_ window: AppWindow) -> Bool { !hasTextField(window) }

    private func hasTextField(_ window: AppWindow) -> Bool {
        switch window {
        case .login(let id): loginWindow(id)?.field != nil
        case .addHost: true
        case .keyChange, .quit, .settings: false
        }
    }

    /// The user closed it, with a button, a key or the red dot. That always means "no".
    public mutating func close(_ window: AppWindow) -> [Effect] {
        switch window {
        case .login(let id): return closeLogin(id)
        case .keyChange: keyChange = nil
        case .quit: quitStep = nil
        case .settings: settings = nil
        case .addHost: isAddingHost = false
        }
        return []
    }
}
