import AppKit
import ForwardPortCore
import SwiftUI

/// The menu bar icon and the popover under it.
@MainActor
final class StatusItemController: NSObject, NSPopoverDelegate {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    private let popover = NSPopover()
    private var reopen = ReopenGuard()

    init(model: AppModel) {
        super.init()
        popover.behavior = .transient
        popover.delegate = self
        popover.contentViewController = NSHostingController(rootView: PopoverView(model: model))
        popover.contentSize = PopoverView.size
        item.button?.target = self
        item.button?.action = #selector(togglePopover)
        model.onStatusChange = { [weak self] status in self?.show(status) }
        show(model.status)
    }

    private func show(_ status: MenuBarStatus) {
        item.button?.image = status.image
        item.button?.toolTip = status.label
        item.button?.setAccessibilityLabel(status.label)
    }

    @objc private func togglePopover() {
        guard let button = item.button else { return }
        if popover.isShown {
            popover.performClose(nil)
            return
        }
        guard reopen.allowsOpening(at: ProcessInfo.processInfo.systemUptime) else { return }
        // Without both of these the popover gets no keys and may stay open on an outside click.
        NSApplication.shared.activate()
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        popover.contentViewController?.view.window?.makeKey()
    }

    // Both, because the closing animation runs between them and the click can end in it.
    func popoverWillClose(_ notification: Notification) {
        reopen.closed(at: ProcessInfo.processInfo.systemUptime)
    }

    func popoverDidClose(_ notification: Notification) {
        reopen.closed(at: ProcessInfo.processInfo.systemUptime)
    }
}

extension MenuBarStatus {
    /// A template image: macOS picks the colour for a light, dark or tinted menu bar.
    fileprivate var image: NSImage {
        let lines = icon
        let image = NSImage(size: NSSize(width: 17, height: 17), flipped: true) { rect in
            let scale = rect.width / CGFloat(IconLine.square)
            NSColor.black.setStroke()
            for line in lines {
                let path = NSBezierPath()
                path.lineWidth = CGFloat(line.width) * scale
                path.lineCapStyle = .round
                path.lineJoinStyle = .round
                for (index, point) in line.points.enumerated() {
                    let place = NSPoint(x: CGFloat(point.x) * scale, y: CGFloat(point.y) * scale)
                    if index == 0 { path.move(to: place) } else { path.line(to: place) }
                }
                path.stroke()
            }
            return true
        }
        image.isTemplate = true
        return image
    }
}
