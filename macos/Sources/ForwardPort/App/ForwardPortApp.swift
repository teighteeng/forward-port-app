import AppKit

@main
enum ForwardPortApp {
    @MainActor
    static func main() {
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        // The app holds its delegate weakly.
        withExtendedLifetime(delegate) { app.run() }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    // `applicationShouldTerminate` is left out on purpose. The app's own Quit asks before it
    // calls `terminate`; a logout, restart or shutdown calls it too and must never wait for us.

    private var statusItem: StatusItemController?
    private var windows: WindowsController?
    private var model: AppModel?
    private var systemEvents: SystemEvents?

    /// Opens no window and no popover: macOS may have started the app at login.
    func applicationDidFinishLaunching(_ notification: Notification) {
        let model = AppModel()
        self.model = model
        statusItem = StatusItemController(model: model)
        windows = WindowsController(model: model)
        NSApplication.shared.mainMenu = MainMenu.make(
            target: self, settings: #selector(openSettings), quit: #selector(quit))
        systemEvents = SystemEvents(
            onWake: { [weak model] in model?.wokeUp() },
            onNetwork: { [weak model] in model?.networkChanged() })
        // Now, not when the popover opens: tunnels that start at login must not wait for it.
        model.connect()
    }

    @objc private func openSettings() {
        model?.perform(.openSettings)
    }

    @objc private func quit() {
        model?.quit()
    }
}
