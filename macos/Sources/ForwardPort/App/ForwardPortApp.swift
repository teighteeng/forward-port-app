import AppKit
import SwiftUI

@main
struct ForwardPortApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    /// An app needs a scene, and this one opens nothing by itself. The windows on screen come
    /// from `WindowsController`, the popover from `StatusItemController`.
    var body: some Scene {
        Settings { EmptyView() }
            .commands {
                // The menu is never on screen, because the app has no Dock icon, but its keys
                // work. SwiftUI adds the Edit menu, without which Command-V does not paste a
                // password.
                CommandGroup(replacing: .appSettings) {
                    Button("Settings…") { delegate.openSettings() }
                        .keyboardShortcut(",")
                }
                CommandGroup(replacing: .newItem) {
                    Button("Close") {
                        NSApplication.shared.sendAction(
                            #selector(NSWindow.performClose(_:)), to: nil, from: nil)
                    }
                    .keyboardShortcut("w")
                }
                CommandGroup(replacing: .appTermination) {
                    Button("Quit Forward Port") { delegate.quit() }
                        .keyboardShortcut("q")
                }
            }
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
        systemEvents = SystemEvents(
            onWake: { [weak model] in model?.wokeUp() },
            onNetwork: { [weak model] in model?.networkChanged() })
        // Now, not when the popover opens: tunnels that start at login must not wait for it.
        model.connect()
    }

    func openSettings() { model?.perform(.openSettings) }

    func quit() { model?.quit() }
}
