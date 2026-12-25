// Stand-in for Apple's AppKit, see run.sh. Only what the app uses, with the signatures from
// developer.apple.com/documentation/appkit, looked up on 2026-12-25. Apple marks NSResponder,
// and so all below it, @MainActor, but not the menu and status item classes. Of the delegate
// protocols only the methods are marked.

@_exported import Foundation

/// Apple's comes from Objective-C. run.sh turns `#selector(name)` into `selector(name)`, which
/// still checks that the method is there.
public struct Selector: Equatable, Sendable {}
public func selector<Method>(_ method: Method) -> Selector { Selector() }
extension NotificationCenter {
    public func addObserver(
        _ observer: Any, selector aSelector: Selector, name aName: NSNotification.Name?,
        object anObject: Any?
    ) {}
}

@MainActor open class NSResponder: NSObject {
    nonisolated public override init() {}
    // In the headers from the protocol NSStandardKeyBindingResponding.
    open func cancelOperation(_ sender: Any?) {}
}

@MainActor open class NSApplication: NSResponder {
    public struct ModalResponse: Equatable, Sendable {
        public static var OK: ModalResponse { ModalResponse() }
    }
    public class var shared: NSApplication { fatalError() }
    public weak var delegate: (any NSApplicationDelegate)?
    public var mainMenu: NSMenu?
    public func run() {}
    public func activate() {}
    @available(*, deprecated) public func activate(ignoringOtherApps flag: Bool) {}
    public func terminate(_ sender: Any?) {}
}

public protocol NSApplicationDelegate: NSObjectProtocol {
    @MainActor func applicationDidFinishLaunching(_ notification: Notification)
}
extension NSApplicationDelegate {
    @MainActor public func applicationDidFinishLaunching(_ notification: Notification) {}
}

/// Apple's is in Foundation.
public enum NSRectEdge: UInt, Sendable { case minX, minY, maxX, maxY }

@MainActor open class NSView: NSResponder {
    public unowned(unsafe) var window: NSWindow? { fatalError() }
    public var bounds: NSRect { get { fatalError() } set {} }
    public var fittingSize: NSSize { fatalError() }
    public var toolTip: String?
    public func setAccessibilityLabel(_ accessibilityLabel: String?) {}
}

@MainActor open class NSControl: NSView {
    public weak var target: AnyObject?
    public var action: Selector?
}

@MainActor open class NSButton: NSControl {
    public var image: NSImage?
}

@MainActor open class NSStatusBarButton: NSButton {}

open class NSStatusBar: NSObject {
    public class var system: NSStatusBar { fatalError() }
    public func statusItem(withLength length: CGFloat) -> NSStatusItem { fatalError() }
}

open class NSStatusItem: NSObject {
    public class var squareLength: CGFloat { fatalError() }
    public var button: NSStatusBarButton? { fatalError() }
}

@MainActor open class NSViewController: NSResponder {
    public var view: NSView { get { fatalError() } set {} }
}

@MainActor open class NSWindow: NSResponder {
    public struct StyleMask: OptionSet, Sendable {
        public let rawValue: UInt
        public init(rawValue: UInt) { self.rawValue = rawValue }
        public static var titled: Self { Self(rawValue: 1) }
        public static var closable: Self { Self(rawValue: 2) }
    }
    public struct CollectionBehavior: OptionSet, Sendable {
        public let rawValue: UInt
        public init(rawValue: UInt) { self.rawValue = rawValue }
        public static var moveToActiveSpace: Self { Self(rawValue: 2) }
    }
    public enum TitleVisibility: Int, Sendable { case visible, hidden }
    public enum OrderingMode: Int, Sendable { case above = 1, below = -1, out = 0 }
    public enum BackingStoreType: UInt, Sendable { case buffered = 2 }

    public init(
        contentRect: NSRect, styleMask style: StyleMask, backing backingStoreType: BackingStoreType,
        defer flag: Bool
    ) {}
    public convenience init(contentViewController: NSViewController) { fatalError() }

    public var styleMask: StyleMask { get { fatalError() } set {} }
    public var collectionBehavior: CollectionBehavior { get { fatalError() } set {} }
    public var title: String { get { fatalError() } set {} }
    public var titleVisibility: TitleVisibility { get { fatalError() } set {} }
    public var isReleasedWhenClosed: Bool { get { fatalError() } set {} }
    public var isRestorable: Bool { get { fatalError() } set {} }
    public weak var delegate: (any NSWindowDelegate)?
    public var frame: NSRect { fatalError() }
    public var windowNumber: Int { fatalError() }
    public var isKeyWindow: Bool { fatalError() }
    public func setContentSize(_ size: NSSize) {}
    public func center() {}
    public func setFrameOrigin(_ point: NSPoint) {}
    public func order(_ place: OrderingMode, relativeTo otherWin: Int) {}
    public func orderFrontRegardless() {}
    public func makeKey() {}
    public func close() {}
    public func performClose(_ sender: Any?) {}
    public var attachedSheet: NSWindow? { fatalError() }
    public func endSheet(_ sheetWindow: NSWindow) {}
}

@MainActor open class NSPanel: NSWindow {}

@MainActor open class NSSavePanel: NSPanel {
    public var showsHiddenFiles: Bool { get { fatalError() } set {} }
    public var directoryURL: URL? { get { fatalError() } set {} }
    public var prompt: String! { get { fatalError() } set {} }
    public var message: String! { get { fatalError() } set {} }
    public var url: URL? { fatalError() }
    public func beginSheetModal(
        for window: NSWindow,
        completionHandler handler: @escaping (NSApplication.ModalResponse) -> Void
    ) {}
}

@MainActor open class NSOpenPanel: NSSavePanel {
    public init() { fatalError() }
    public var canChooseFiles: Bool { get { fatalError() } set {} }
    public var canChooseDirectories: Bool { get { fatalError() } set {} }
    public var allowsMultipleSelection: Bool { get { fatalError() } set {} }
    public var resolvesAliases: Bool { get { fatalError() } set {} }
}

public protocol NSWindowDelegate: NSObjectProtocol {
    @MainActor func windowDidBecomeKey(_ notification: Notification)
    @MainActor func windowWillClose(_ notification: Notification)
}
extension NSWindowDelegate {
    @MainActor public func windowDidBecomeKey(_ notification: Notification) {}
    @MainActor public func windowWillClose(_ notification: Notification) {}
}

@MainActor open class NSPopover: NSResponder {
    public enum Behavior: Int, Sendable { case applicationDefined, transient, semitransient }
    public var behavior: Behavior { get { fatalError() } set {} }
    public weak var delegate: (any NSPopoverDelegate)?
    public var contentViewController: NSViewController?
    public var contentSize: NSSize { get { fatalError() } set {} }
    public var isShown: Bool { fatalError() }
    public func show(
        relativeTo positioningRect: NSRect, of positioningView: NSView, preferredEdge: NSRectEdge
    ) {}
    public func performClose(_ sender: Any?) {}
}

public protocol NSPopoverDelegate: NSObjectProtocol {
    @MainActor func popoverWillShow(_ notification: Notification)
    @MainActor func popoverWillClose(_ notification: Notification)
    @MainActor func popoverDidClose(_ notification: Notification)
}
extension NSPopoverDelegate {
    @MainActor public func popoverWillShow(_ notification: Notification) {}
    @MainActor public func popoverWillClose(_ notification: Notification) {}
    @MainActor public func popoverDidClose(_ notification: Notification) {}
}

open class NSMenu: NSObject {
    public init(title: String) {}
    public override init() {}
    public func addItem(_ newItem: NSMenuItem) {}
}

open class NSMenuItem: NSObject {
    public init(title string: String, action selector: Selector?, keyEquivalent charCode: String) {}
    public weak var target: AnyObject?
    public var submenu: NSMenu?
}

@MainActor open class NSText: NSView {
    public func cut(_ sender: Any?) {}
    public func copy(_ sender: Any?) {}
    public func paste(_ sender: Any?) {}
    public func selectAll(_ sender: Any?) {}
}

open class NSImage: NSObject {
    public convenience init(
        size: NSSize, flipped drawingHandlerShouldBeCalledWithFlippedContext: Bool,
        drawingHandler: @escaping (NSRect) -> Bool
    ) { fatalError() }
    public var isTemplate: Bool { get { fatalError() } set {} }
}

open class NSColor: NSObject {
    public class var black: NSColor { fatalError() }
    public func setStroke() {}
}

open class NSBezierPath: NSObject {
    public enum LineCapStyle: UInt, Sendable { case butt, round, square }
    public enum LineJoinStyle: UInt, Sendable { case miter, round, bevel }
    public var lineWidth: CGFloat { get { fatalError() } set {} }
    public var lineCapStyle: LineCapStyle { get { fatalError() } set {} }
    public var lineJoinStyle: LineJoinStyle { get { fatalError() } set {} }
    public func move(to point: NSPoint) {}
    public func line(to point: NSPoint) {}
    public func stroke() {}
}

open class NSPasteboard: NSObject {
    public struct PasteboardType: Hashable, Sendable {
        public static let string = PasteboardType()
    }
    public class var general: NSPasteboard { fatalError() }
    @discardableResult public func clearContents() -> Int { 0 }
    @discardableResult
    public func setString(_ string: String, forType dataType: PasteboardType) -> Bool { false }
}

open class NSWorkspace: NSObject {
    public class var shared: NSWorkspace { fatalError() }
    public class var didWakeNotification: NSNotification.Name { fatalError() }
    public var notificationCenter: NotificationCenter { fatalError() }
    @discardableResult public func open(_ url: URL) -> Bool { false }
}
