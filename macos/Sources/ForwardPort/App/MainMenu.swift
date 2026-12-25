import AppKit

/// Never on screen, because the app has no Dock icon. But macOS finds the keys of a text field
/// here: without it, Command-V does not paste a password.
@MainActor
enum MainMenu {
    static func make(target: AnyObject, settings: Selector, quit: Selector) -> NSMenu {
        let settingsItem = NSMenuItem(title: "Settings…", action: settings, keyEquivalent: ",")
        settingsItem.target = target
        let quitItem = NSMenuItem(title: "Quit Forward Port", action: quit, keyEquivalent: "q")
        quitItem.target = target
        let menu = NSMenu()
        add("Forward Port", [settingsItem, quitItem], to: menu)
        add(
            "File",
            [
                NSMenuItem(
                    title: "Close", action: #selector(NSWindow.performClose(_:)),
                    keyEquivalent: "w")
            ], to: menu)
        add(
            "Edit",
            [
                NSMenuItem(
                    title: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x"),
                NSMenuItem(
                    title: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c"),
                NSMenuItem(
                    title: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v"),
                NSMenuItem(
                    title: "Select All", action: #selector(NSText.selectAll(_:)),
                    keyEquivalent: "a"),
            ], to: menu)
        return menu
    }

    private static func add(_ title: String, _ items: [NSMenuItem], to menu: NSMenu) {
        let submenu = NSMenu(title: title)
        for item in items { submenu.addItem(item) }
        let holder = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        holder.submenu = submenu
        menu.addItem(holder)
    }
}
