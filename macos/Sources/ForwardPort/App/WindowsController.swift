import AppKit
import ForwardPortCore
import SwiftUI

// The AppKit calls that are new in M4a and M4b were looked up on 2026-12-25 at
// developer.apple.com/documentation/appkit: all exist in macOS 15 and none is deprecated. New in
// M4b: `windowDidBecomeKey`, `attachedSheet`, `endSheet`, and NSOpenPanel with
// `beginSheetModal(for:completionHandler:)`.

/// Keeps the windows on screen the same as `PopoverModel.windows`.
@MainActor
final class WindowsController: NSObject, NSWindowDelegate {
    private let model: AppModel
    private var shown: [AppWindow: NSWindow] = [:]

    init(model: AppModel) {
        self.model = model
        super.init()
        model.onChange = { [weak self] in self?.update() }
        model.bringToFront = { [weak self] window in self?.bringToFront(window) }
        model.chooseKeyFile = { [weak self] in self?.chooseKeyFile() }
    }

    private func update() {
        // New ones first: one that closes hands the keyboard to any other window, which can be
        // a login that waits for a password. Asked again each time: opening one closes the
        // popover, which leads back here.
        for id in model.popover.windows where shown[id] == nil {
            if model.popover.windows.contains(id) { open(id) }
        }
        for (id, window) in shown {
            if model.popover.windows.contains(id) {
                window.title = model.popover.title(of: id) ?? window.title
            } else {
                // Taken out first, so that `windowWillClose` knows it was not the user.
                shown[id] = nil
                if let sheet = window.attachedSheet { window.endSheet(sheet) }
                window.close()
            }
        }
    }

    private func open(_ id: AppWindow) {
        let content = NSHostingController(rootView: WindowView(model: model, window: id))
        // The window follows when a longer question takes the place of a short one.
        content.sizingOptions = .preferredContentSize
        let window = DialogWindow(contentViewController: content)
        window.styleMask = [.titled, .closable]
        window.title = model.popover.title(of: id) ?? ""
        // The heading in the window says it already.
        window.titleVisibility = id.showsTitleInBar ? .visible : .hidden
        window.isReleasedWhenClosed = false
        // Nothing of a login is written to disk for the next start.
        window.isRestorable = false
        // If the Mac check says that a window does not show while another app is in full screen:
        // make this [.moveToActiveSpace, .fullScreenAuxiliary].
        window.collectionBehavior = .moveToActiveSpace
        window.delegate = self
        window.setContentSize(content.view.fittingSize)
        window.center()
        let step = CGFloat(shown.count) * 28
        window.setFrameOrigin(
            NSPoint(x: window.frame.origin.x + step, y: window.frame.origin.y - step))

        // While the user picks a file, the sheet has the keys of its window.
        let key = shown.first {
            $0.value.isKeyWindow || $0.value.attachedSheet?.isKeyWindow == true
        }
        shown[id] = window
        if let key, !model.popover.givesUpKeyboard(key.key) {
            window.order(.below, relativeTo: key.value.windowNumber)
        } else {
            bringToFront(id)
        }
    }

    private func bringToFront(_ id: AppWindow) {
        guard let window = shown[id] else { return }
        // Without a Dock icon the app is not active by itself. macOS may refuse to make it
        // active when the user has gone to another app; the window is in front even then.
        NSApplication.shared.activate()
        window.orderFrontRegardless()
        window.makeKey()
    }

    private func chooseKeyFile() {
        guard let window = shown[.addHost], window.attachedSheet == nil else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        // Keys are usually in ~/.ssh, a folder that Finder hides.
        panel.showsHiddenFiles = true
        panel.directoryURL = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".ssh", isDirectory: true)
        // The user's own link, not the file behind it.
        panel.resolvesAliases = false
        panel.prompt = "Choose"
        panel.message = "Forward Port keeps only the path of the key file. It never reads the file."
        panel.beginSheetModal(for: window) { [weak self] response in
            // Only the path. The file itself is ssh's business.
            guard response == .OK, let path = panel.url?.path else { return }
            self?.model.popover.keyFileChosen(path)
        }
    }

    func windowDidBecomeKey(_ notification: Notification) {
        guard let window = notification.object as? NSWindow,
            let id = shown.first(where: { $0.value === window })?.key
        else { return }
        model.gotKeyboard(id)
    }

    func windowWillClose(_ notification: Notification) {
        guard let closing = notification.object as? NSWindow,
            let id = shown.first(where: { $0.value === closing })?.key
        else { return }
        shown[id] = nil
        model.close(id)
    }
}

/// Escape closes it, as it closes a panel.
private final class DialogWindow: NSWindow {
    override func cancelOperation(_ sender: Any?) {
        performClose(sender)
    }
}
