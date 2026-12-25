import AppKit
import ForwardPortCore
import SwiftUI

// The AppKit calls that are new in M4a were looked up on 2026-12-25 at
// developer.apple.com/documentation/appkit: all exist in macOS 15 and none is deprecated.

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
        window.titleVisibility = .hidden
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

        let key = shown.first { $0.value.isKeyWindow }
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
