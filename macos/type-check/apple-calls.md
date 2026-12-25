# Apple calls, checked against Apple's pages

Read on 2026-12-25, for the first build on a Mac. **App target not compiled.** Every "OK" below means: the call in our code fits the signature on the page, exists in macOS 15 and gives no deprecation warning for that target. It does not mean that a compiler saw it.

- Source: the data behind each linked page (`developer.apple.com/tutorials/data/documentation/<path>.json`), release notes for Xcode 26 to 27.3 and macOS 26 to 27.3. The newest Xcode is 27.3, with Swift 6.4.
- "not given": the page names macOS but no first version. Apple does this for old AppKit calls. "10.0" to "14.0" are all before our minimum, 15.0.
- "yes, from NSResponder": the page of the class or call does not say it, the page of `NSResponder` does.
- "Name occurs in" is a text search, so a common word can list a file too many.
- Where a page has several overloads, the table shows the one our code gets.

## What changed or needs care

| What | Verdict |
|---|---|
| `@State` | A macro in Xcode 27 ([notes](https://developer.apple.com/documentation/macos-release-notes/macos-27-release-notes)), and it breaks some code: a start value together with an assignment in `init`, and structs with only private members. We have neither. The stand-in is still the old property wrapper. |
| Private `@State` beside a generated `init` | Works by [SE-0502](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0502-exclude-private-from-memberwise-init.md), in Swift 6.4. A copy of our two cases with hand-written accessors compiled in Swift 6.4.4 on Linux; Apple's real macro was not tried. |
| `NSMenu`, `NSMenuItem`, `NSStatusBar`, `NSStatusItem` | The stand-in had them on the main actor, Apple does not. Fixed; our code fits both. |
| `NSApplicationDelegate`, `NSWindowDelegate`, `NSPopoverDelegate` | The stand-in marked the whole protocol, Apple marks the methods. Fixed; our code fits both. |
| `NSRectEdge` | The stand-in made it a CoreGraphics type, it is an enum in Foundation. Fixed. |
| `#selector` | `run.sh` removes `@objc`, so it cannot see a missing one. Read by hand: `openSettings`, `quit`, `togglePopover` and `wokeUp` all have it, and the others (`performClose`, `cut`, `copy`, `paste`, `selectAll`) are Apple's own. |
| Delegate methods | Optional at Apple, so a wrong name would compile and never be called. All six names and types match the pages. |
| Names in `ForwardPortCore` | Compared with the page index of SwiftUI, AppKit, Foundation and 26 other modules. Only `Link` exists twice (SwiftUI), and the app target never writes it. |

## App target

### AppKit

| Call | Signature on the page | macOS | Main actor | Name occurs in | Verdict |
|---|---|---|---|---|---|
| [NSApplication](https://developer.apple.com/documentation/appkit/nsapplication) | `class NSApplication` | not given | yes, from NSResponder | AppModel, ForwardPortApp, StatusItemController and more | OK |
| [NSApplication.shared](https://developer.apple.com/documentation/appkit/nsapplication/shared) | `class var shared: NSApplication { get }` | not given | yes, from NSResponder | AppModel, ForwardPortApp, StatusItemController and more | OK |
| [NSApplication.delegate](https://developer.apple.com/documentation/appkit/nsapplication/delegate) | `weak var delegate: (any NSApplicationDelegate)? { get set }` | not given | yes, from NSResponder | ForwardPortApp, StatusItemController, WindowsController | OK |
| [NSApplication.run()](https://developer.apple.com/documentation/appkit/nsapplication/run%28%29) | `func run()` | not given | yes, from NSResponder | AppModel, ForwardPortApp | OK |
| [NSApplication.mainMenu](https://developer.apple.com/documentation/appkit/nsapplication/mainmenu) | `var mainMenu: NSMenu? { get set }` | not given | yes, from NSResponder | ForwardPortApp | OK |
| [NSApplication.activate()](https://developer.apple.com/documentation/appkit/nsapplication/activate%28%29) | `func activate()` | 14.0 | yes, from NSResponder | StatusItemController, WindowsController | OK |
| [NSApplication.terminate(_:)](https://developer.apple.com/documentation/appkit/nsapplication/terminate%28_:%29) | `func terminate(_ sender: Any?)` | not given | yes, from NSResponder | AppModel | OK |
| [NSApplicationDelegate](https://developer.apple.com/documentation/appkit/nsapplicationdelegate) | `protocol NSApplicationDelegate : NSObjectProtocol` | not given | no | ForwardPortApp | OK. Stand-in fixed: only the methods are marked, not the protocol |
| [NSApplicationDelegate.applicationDidFinishLaunching(_:)](https://developer.apple.com/documentation/appkit/nsapplicationdelegate/applicationdidfinishlaunching%28_:%29) | `@MainActor optional func applicationDidFinishLaunching(_ notification: Notification)` | 10.10 | yes | ForwardPortApp | OK |
| [NSMenu](https://developer.apple.com/documentation/appkit/nsmenu) | `class NSMenu` | not given | no | MainMenu | OK. Stand-in fixed: Apple does not mark it for the main actor |
| [NSMenu.init(title:)](https://developer.apple.com/documentation/appkit/nsmenu/init%28title:%29) | `init(title: String)` | not given | no | MainMenu | OK |
| [NSMenu.addItem(_:)](https://developer.apple.com/documentation/appkit/nsmenu/additem%28_:%29) | `func addItem(_ newItem: NSMenuItem)` | not given | no | MainMenu | OK |
| [NSMenuItem](https://developer.apple.com/documentation/appkit/nsmenuitem) | `class NSMenuItem` | not given | no | MainMenu | OK. Stand-in fixed: Apple does not mark it for the main actor |
| [NSMenuItem.init(title:action:keyEquivalent:)](https://developer.apple.com/documentation/appkit/nsmenuitem/init%28title:action:keyequivalent:%29) | `init(title string: String, action selector: Selector?, keyEquivalent charCode: String)` | not given | no | MainMenu | OK |
| [NSMenuItem.target](https://developer.apple.com/documentation/appkit/nsmenuitem/target) | `weak var target: AnyObject? { get set }` | not given | no | ForwardPortApp, MainMenu, StatusItemController | OK |
| [NSMenuItem.submenu](https://developer.apple.com/documentation/appkit/nsmenuitem/submenu) | `var submenu: NSMenu? { get set }` | not given | no | MainMenu | OK |
| [NSWindow](https://developer.apple.com/documentation/appkit/nswindow) | `@MainActor class NSWindow` | not given | yes | MainMenu, WindowsController | OK |
| [NSWindow.performClose(_:)](https://developer.apple.com/documentation/appkit/nswindow/performclose%28_:%29) | `func performClose(_ sender: Any?)` | not given | yes, from NSResponder | MainMenu, StatusItemController, WindowsController | OK |
| [NSText](https://developer.apple.com/documentation/appkit/nstext) | `class NSText` | not given | yes, from NSResponder | MainMenu | OK |
| [NSText.cut(_:)](https://developer.apple.com/documentation/appkit/nstext/cut%28_:%29) | `func cut(_ sender: Any?)` | not given | yes, from NSResponder | MainMenu, PartViews | OK |
| [NSText.copy(_:)](https://developer.apple.com/documentation/appkit/nstext/copy%28_:%29) | `func copy(_ sender: Any?)` | not given | yes, from NSResponder | AppModel, MainMenu | OK |
| [NSText.paste(_:)](https://developer.apple.com/documentation/appkit/nstext/paste%28_:%29) | `func paste(_ sender: Any?)` | not given | yes, from NSResponder | MainMenu | OK |
| [NSText.selectAll(_:)](https://developer.apple.com/documentation/appkit/nstext/selectall%28_:%29) | `func selectAll(_ sender: Any?)` | not given | yes, from NSResponder | MainMenu | OK |
| [NSStatusBar](https://developer.apple.com/documentation/appkit/nsstatusbar) | `class NSStatusBar` | not given | no | StatusItemController | OK. Stand-in fixed: Apple does not mark it for the main actor |
| [NSStatusBar.system](https://developer.apple.com/documentation/appkit/nsstatusbar/system) | `class var system: NSStatusBar { get }` | not given | no | HostDetailView, StatusItemController | OK |
| [NSStatusBar.statusItem(withLength:)](https://developer.apple.com/documentation/appkit/nsstatusbar/statusitem%28withlength:%29) | `func statusItem(withLength length: CGFloat) -> NSStatusItem` | not given | no | ForwardPortApp, StatusItemController | OK |
| [NSStatusItem](https://developer.apple.com/documentation/appkit/nsstatusitem) | `class NSStatusItem` | not given | no | StatusItemController | OK. Stand-in fixed: Apple does not mark it for the main actor |
| [NSStatusItem.squareLength](https://developer.apple.com/documentation/appkit/nsstatusitem/squarelength) | `class let squareLength: CGFloat` | not given | no | StatusItemController | OK |
| [NSStatusItem.button](https://developer.apple.com/documentation/appkit/nsstatusitem/button) | `var button: NSStatusBarButton? { get }` | 10.10 | no | MacCheckView, PartViews, PopoverView and more | OK |
| [NSStatusBarButton](https://developer.apple.com/documentation/appkit/nsstatusbarbutton) | `class NSStatusBarButton` | 10.10 | yes, from NSResponder |  | OK |
| [NSControl.target](https://developer.apple.com/documentation/appkit/nscontrol/target) | `weak var target: AnyObject? { get set }` | not given | yes, from NSResponder | ForwardPortApp, MainMenu, StatusItemController | OK |
| [NSControl.action](https://developer.apple.com/documentation/appkit/nscontrol/action) | `var action: Selector? { get set }` | not given | yes, from NSResponder | AppModel, HostDetailView, MainMenu and more | OK |
| [NSButton.image](https://developer.apple.com/documentation/appkit/nsbutton/image) | `var image: NSImage? { get set }` | not given | yes, from NSResponder | StatusItemController | OK |
| [NSView.toolTip](https://developer.apple.com/documentation/appkit/nsview/tooltip) | `var toolTip: String? { get set }` | not given | yes, from NSResponder | StatusItemController | OK |
| [NSView.bounds](https://developer.apple.com/documentation/appkit/nsview/bounds) | `var bounds: NSRect { get set }` | not given | yes, from NSResponder | StatusItemController | OK |
| [NSView.window](https://developer.apple.com/documentation/appkit/nsview/window) | `unowned(unsafe) var window: NSWindow? { get }` | not given | yes, from NSResponder | AddHostView, AppModel, StatusItemController and more | OK |
| [NSView.fittingSize](https://developer.apple.com/documentation/appkit/nsview/fittingsize) | `var fittingSize: NSSize { get }` | 10.7 | yes, from NSResponder | WindowsController | OK. See the end for its value with `.preferredContentSize` |
| [NSAccessibilityProtocol](https://developer.apple.com/documentation/appkit/nsaccessibilityprotocol) | `protocol NSAccessibilityProtocol : NSObjectProtocol` | not given | no |  | OK |
| [NSAccessibilityProtocol.setAccessibilityLabel(_:)](https://developer.apple.com/documentation/appkit/nsaccessibilityprotocol/setaccessibilitylabel%28_:%29) | `func setAccessibilityLabel(_ accessibilityLabel: String?)` | 10.10 | no | StatusItemController | OK |
| [NSPopover](https://developer.apple.com/documentation/appkit/nspopover) | `class NSPopover` | 10.7 | yes, from NSResponder | StatusItemController | OK |
| [NSPopover.init()](https://developer.apple.com/documentation/appkit/nspopover/init%28%29) | `init()` | 10.7 | yes, from NSResponder | StatusItemController | OK |
| [NSPopover.behavior](https://developer.apple.com/documentation/appkit/nspopover/behavior-swift.property) | `var behavior: NSPopover.Behavior { get set }` | 10.7 | yes, from NSResponder | StatusItemController | OK |
| [NSPopover.Behavior.transient](https://developer.apple.com/documentation/appkit/nspopover/behavior-swift.enum/transient) | `case transient` | not given | no | StatusItemController | OK |
| [NSPopover.delegate](https://developer.apple.com/documentation/appkit/nspopover/delegate) | `@IBOutlet weak var delegate: (any NSPopoverDelegate)? { get set }` | 10.7 | yes, from NSResponder | ForwardPortApp, StatusItemController, WindowsController | OK |
| [NSPopover.contentViewController](https://developer.apple.com/documentation/appkit/nspopover/contentviewcontroller) | `@IBOutlet var contentViewController: NSViewController? { get set }` | 10.7 | yes, from NSResponder | StatusItemController, WindowsController | OK |
| [NSPopover.contentSize](https://developer.apple.com/documentation/appkit/nspopover/contentsize) | `var contentSize: NSSize { get set }` | 10.7 | yes, from NSResponder | StatusItemController | OK |
| [NSPopover.isShown](https://developer.apple.com/documentation/appkit/nspopover/isshown) | `var isShown: Bool { get }` | 10.7 | yes, from NSResponder | AppModel, PopoverView, StatusItemController | OK |
| [NSPopover.show(relativeTo:of:preferredEdge:)](https://developer.apple.com/documentation/appkit/nspopover/show%28relativeto:of:preferrededge:%29) | `func show(relativeTo positioningRect: NSRect, of positioningView: NSView, preferredEdge: NSRectEdge)` | 10.7 | yes, from NSResponder | AppModel, PopoverView, SettingsView and more | OK |
| [NSPopover.performClose(_:)](https://developer.apple.com/documentation/appkit/nspopover/performclose%28_:%29) | `@IBAction func performClose(_ sender: Any?)` | 10.7 | yes, from NSResponder | MainMenu, StatusItemController, WindowsController | OK |
| [NSPopoverDelegate](https://developer.apple.com/documentation/appkit/nspopoverdelegate) | `protocol NSPopoverDelegate : NSObjectProtocol` | not given | no | StatusItemController | OK. Stand-in fixed: only the methods are marked, not the protocol |
| [NSPopoverDelegate.popoverWillShow(_:)](https://developer.apple.com/documentation/appkit/nspopoverdelegate/popoverwillshow%28_:%29) | `@MainActor optional func popoverWillShow(_ notification: Notification)` | 10.10 | yes | StatusItemController | OK |
| [NSPopoverDelegate.popoverWillClose(_:)](https://developer.apple.com/documentation/appkit/nspopoverdelegate/popoverwillclose%28_:%29) | `@MainActor optional func popoverWillClose(_ notification: Notification)` | 10.10 | yes | StatusItemController | OK |
| [NSPopoverDelegate.popoverDidClose(_:)](https://developer.apple.com/documentation/appkit/nspopoverdelegate/popoverdidclose%28_:%29) | `@MainActor optional func popoverDidClose(_ notification: Notification)` | 10.10 | yes | StatusItemController | OK |
| [NSViewController](https://developer.apple.com/documentation/appkit/nsviewcontroller) | `class NSViewController` | 10.5 | yes, from NSResponder |  | OK |
| [NSViewController.view](https://developer.apple.com/documentation/appkit/nsviewcontroller/view) | `@IBOutlet var view: NSView { get set }` | 10.5 | yes, from NSResponder | StatusItemController, WindowsController | OK |
| [NSImage](https://developer.apple.com/documentation/appkit/nsimage) | `class NSImage` | not given | no | StatusItemController | OK |
| [NSImage.init(size:flipped:drawingHandler:)](https://developer.apple.com/documentation/appkit/nsimage/init%28size:flipped:drawinghandler:%29) | `convenience init(size: NSSize, flipped drawingHandlerShouldBeCalledWithFlippedContext: Bool, drawingHandler: @escaping (NSRect) -> Bool)` | 10.8 | no | StatusItemController | OK. May draw on any thread: the closure belongs to no actor and holds only values |
| [NSImage.isTemplate](https://developer.apple.com/documentation/appkit/nsimage/istemplate) | `var isTemplate: Bool { get set }` | 10.5 | no | StatusItemController | OK |
| [NSColor](https://developer.apple.com/documentation/appkit/nscolor) | `class NSColor` | not given | no | StatusItemController | OK |
| [NSColor.black](https://developer.apple.com/documentation/appkit/nscolor/black) | `class var black: NSColor { get }` | not given | no | StatusItemController | OK |
| [NSColor.setStroke()](https://developer.apple.com/documentation/appkit/nscolor/setstroke%28%29) | `func setStroke()` | not given | no | StatusItemController | OK |
| [NSBezierPath](https://developer.apple.com/documentation/appkit/nsbezierpath) | `class NSBezierPath` | not given | no | StatusItemController | OK |
| [NSBezierPath.lineWidth](https://developer.apple.com/documentation/appkit/nsbezierpath/linewidth) | `var lineWidth: CGFloat { get set }` | not given | no | StatusItemController | OK |
| [NSBezierPath.lineCapStyle](https://developer.apple.com/documentation/appkit/nsbezierpath/linecapstyle-swift.property) | `var lineCapStyle: NSBezierPath.LineCapStyle { get set }` | not given | no | StatusItemController | OK |
| [NSBezierPath.LineCapStyle.round](https://developer.apple.com/documentation/appkit/nsbezierpath/linecapstyle-swift.enum/round) | `case round` | not given | no | StatusItemController | OK |
| [NSBezierPath.lineJoinStyle](https://developer.apple.com/documentation/appkit/nsbezierpath/linejoinstyle-swift.property) | `var lineJoinStyle: NSBezierPath.LineJoinStyle { get set }` | not given | no | StatusItemController | OK |
| [NSBezierPath.LineJoinStyle.round](https://developer.apple.com/documentation/appkit/nsbezierpath/linejoinstyle-swift.enum/round) | `case round` | not given | no | StatusItemController | OK |
| [NSBezierPath.move(to:)](https://developer.apple.com/documentation/appkit/nsbezierpath/move%28to:%29) | `func move(to point: NSPoint)` | not given | no | StatusItemController | OK |
| [NSBezierPath.line(to:)](https://developer.apple.com/documentation/appkit/nsbezierpath/line%28to:%29) | `func line(to point: NSPoint)` | not given | no | HostDetailView, HostListView, PartViews and more | OK |
| [NSBezierPath.stroke()](https://developer.apple.com/documentation/appkit/nsbezierpath/stroke%28%29) | `func stroke()` | not given | no | StatusItemController | OK |
| [NSPasteboard](https://developer.apple.com/documentation/appkit/nspasteboard) | `class NSPasteboard` | not given | no | AppModel | OK |
| [NSPasteboard.general](https://developer.apple.com/documentation/appkit/nspasteboard/general) | `class var general: NSPasteboard { get }` | not given | no | AppModel | OK |
| [NSPasteboard.clearContents()](https://developer.apple.com/documentation/appkit/nspasteboard/clearcontents%28%29) | `func clearContents() -> Int` | 10.6 | no | AppModel | OK |
| [NSPasteboard.setString(_:forType:)](https://developer.apple.com/documentation/appkit/nspasteboard/setstring%28_:fortype:%29) | `func setString(_ string: String, forType dataType: NSPasteboard.PasteboardType) -> Bool` | not given | no | AppModel | OK |
| [NSPasteboard.PasteboardType.string](https://developer.apple.com/documentation/appkit/nspasteboard/pasteboardtype/string) | `static let string: NSPasteboard.PasteboardType` | 10.6 | no | AppModel | OK |
| [NSWorkspace](https://developer.apple.com/documentation/appkit/nsworkspace) | `class NSWorkspace` | not given | no | AppModel, SystemEvents | OK |
| [NSWorkspace.shared](https://developer.apple.com/documentation/appkit/nsworkspace/shared) | `class var shared: NSWorkspace { get }` | not given | no | AppModel, ForwardPortApp, StatusItemController and more | OK |
| [NSWorkspace.open(_:)](https://developer.apple.com/documentation/appkit/nsworkspace/open%28_:%29) | `func open(_ url: URL) -> Bool` | not given | no | AppModel, WindowsController | OK |
| [NSWorkspace.notificationCenter](https://developer.apple.com/documentation/appkit/nsworkspace/notificationcenter) | `var notificationCenter: NotificationCenter { get }` | not given | no | SystemEvents | OK |
| [NSWorkspace.didWakeNotification](https://developer.apple.com/documentation/appkit/nsworkspace/didwakenotification) | `class let didWakeNotification: NSNotification.Name` | not given | no | SystemEvents | OK |
| [NSWindow.init(contentViewController:)](https://developer.apple.com/documentation/appkit/nswindow/init%28contentviewcontroller:%29) | `convenience init(contentViewController: NSViewController)` | 10.10 | yes, from NSResponder | MainMenu, WindowsController | OK. Returns `instancetype` in the header and NSWindow has one designated init, so `DialogWindow` inherits it |
| [NSWindow.styleMask](https://developer.apple.com/documentation/appkit/nswindow/stylemask-swift.property) | `var styleMask: NSWindow.StyleMask { get set }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.StyleMask.titled](https://developer.apple.com/documentation/appkit/nswindow/stylemask-swift.struct/titled) | `static var titled: NSWindow.StyleMask { get }` | not given | no | WindowsController | OK |
| [NSWindow.StyleMask.closable](https://developer.apple.com/documentation/appkit/nswindow/stylemask-swift.struct/closable) | `static var closable: NSWindow.StyleMask { get }` | not given | no | WindowsController | OK |
| [NSWindow.title](https://developer.apple.com/documentation/appkit/nswindow/title) | `var title: String { get set }` | not given | yes, from NSResponder | AddHostView, AppModel, HostDetailView and more | OK |
| [NSWindow.titleVisibility](https://developer.apple.com/documentation/appkit/nswindow/titlevisibility-swift.property) | `var titleVisibility: NSWindow.TitleVisibility { get set }` | 10.10 | yes, from NSResponder | WindowsController | OK |
| [NSWindow.TitleVisibility.hidden](https://developer.apple.com/documentation/appkit/nswindow/titlevisibility-swift.enum/hidden) | `case hidden` | 10.10 | no | PartViews, PopoverView, SettingsView and more | OK |
| [NSWindow.isReleasedWhenClosed](https://developer.apple.com/documentation/appkit/nswindow/isreleasedwhenclosed) | `var isReleasedWhenClosed: Bool { get set }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.isRestorable](https://developer.apple.com/documentation/appkit/nswindow/isrestorable) | `var isRestorable: Bool { get set }` | 10.7 | yes, from NSResponder | WindowsController | OK |
| [NSWindow.collectionBehavior](https://developer.apple.com/documentation/appkit/nswindow/collectionbehavior-swift.property) | `var collectionBehavior: NSWindow.CollectionBehavior { get set }` | 10.5 | yes, from NSResponder | WindowsController | OK |
| [NSWindow.CollectionBehavior.moveToActiveSpace](https://developer.apple.com/documentation/appkit/nswindow/collectionbehavior-swift.struct/movetoactivespace) | `static var moveToActiveSpace: NSWindow.CollectionBehavior { get }` | 10.5 | no | WindowsController | OK |
| [NSWindow.delegate](https://developer.apple.com/documentation/appkit/nswindow/delegate) | `weak var delegate: (any NSWindowDelegate)? { get set }` | not given | yes, from NSResponder | ForwardPortApp, StatusItemController, WindowsController | OK |
| [NSWindow.setContentSize(_:)](https://developer.apple.com/documentation/appkit/nswindow/setcontentsize%28_:%29) | `func setContentSize(_ size: NSSize)` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.center()](https://developer.apple.com/documentation/appkit/nswindow/center%28%29) | `func center()` | not given | yes, from NSResponder | PartViews, WindowsController | OK |
| [NSWindow.frame](https://developer.apple.com/documentation/appkit/nswindow/frame) | `var frame: NSRect { get }` | not given | yes, from NSResponder | AddHostView, HostDetailView, HostListView and more | OK |
| [NSWindow.setFrameOrigin(_:)](https://developer.apple.com/documentation/appkit/nswindow/setframeorigin%28_:%29) | `func setFrameOrigin(_ point: NSPoint)` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.isKeyWindow](https://developer.apple.com/documentation/appkit/nswindow/iskeywindow) | `var isKeyWindow: Bool { get }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.windowNumber](https://developer.apple.com/documentation/appkit/nswindow/windownumber) | `var windowNumber: Int { get }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.order(_:relativeTo:)](https://developer.apple.com/documentation/appkit/nswindow/order%28_:relativeto:%29) | `func order(_ place: NSWindow.OrderingMode, relativeTo otherWin: Int)` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.OrderingMode.below](https://developer.apple.com/documentation/appkit/nswindow/orderingmode/below) | `case below` | not given | no | WindowsController | OK |
| [NSWindow.orderFrontRegardless()](https://developer.apple.com/documentation/appkit/nswindow/orderfrontregardless%28%29) | `func orderFrontRegardless()` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.makeKey()](https://developer.apple.com/documentation/appkit/nswindow/makekey%28%29) | `func makeKey()` | not given | yes, from NSResponder | StatusItemController, WindowsController | OK |
| [NSWindow.close()](https://developer.apple.com/documentation/appkit/nswindow/close%28%29) | `func close()` | not given | yes, from NSResponder | AppModel, WindowsController | OK |
| [NSWindow.attachedSheet](https://developer.apple.com/documentation/appkit/nswindow/attachedsheet) | `var attachedSheet: NSWindow? { get }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSWindow.endSheet(_:)](https://developer.apple.com/documentation/appkit/nswindow/endsheet%28_:%29-4dmmq) | `func endSheet(_ sheetWindow: NSWindow)` | 10.9 | yes, from NSResponder | WindowsController | OK |
| [NSWindowDelegate](https://developer.apple.com/documentation/appkit/nswindowdelegate) | `protocol NSWindowDelegate : NSObjectProtocol` | not given | no | WindowsController | OK. Stand-in fixed: only the methods are marked, not the protocol |
| [NSWindowDelegate.windowDidBecomeKey(_:)](https://developer.apple.com/documentation/appkit/nswindowdelegate/windowdidbecomekey%28_:%29) | `@MainActor optional func windowDidBecomeKey(_ notification: Notification)` | 10.10 | yes | WindowsController | OK |
| [NSWindowDelegate.windowWillClose(_:)](https://developer.apple.com/documentation/appkit/nswindowdelegate/windowwillclose%28_:%29) | `@MainActor optional func windowWillClose(_ notification: Notification)` | 10.10 | yes | WindowsController | OK |
| [NSResponder](https://developer.apple.com/documentation/appkit/nsresponder) | `@MainActor class NSResponder` | not given | yes |  | OK |
| [NSStandardKeyBindingResponding.cancelOperation(_:)](https://developer.apple.com/documentation/appkit/nsstandardkeybindingresponding/canceloperation%28_:%29) | `optional func cancelOperation(_ sender: Any?)` | not given | no | WindowsController | OK. NSResponder adopts the protocol, so `override` is right |
| [NSOpenPanel](https://developer.apple.com/documentation/appkit/nsopenpanel) | `class NSOpenPanel` | not given | yes, from NSResponder | WindowsController | OK |
| [NSOpenPanel.canChooseFiles](https://developer.apple.com/documentation/appkit/nsopenpanel/canchoosefiles) | `var canChooseFiles: Bool { get set }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSOpenPanel.canChooseDirectories](https://developer.apple.com/documentation/appkit/nsopenpanel/canchoosedirectories) | `var canChooseDirectories: Bool { get set }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSOpenPanel.allowsMultipleSelection](https://developer.apple.com/documentation/appkit/nsopenpanel/allowsmultipleselection) | `var allowsMultipleSelection: Bool { get set }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSOpenPanel.resolvesAliases](https://developer.apple.com/documentation/appkit/nsopenpanel/resolvesaliases) | `var resolvesAliases: Bool { get set }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSSavePanel](https://developer.apple.com/documentation/appkit/nssavepanel) | `@MainActor class NSSavePanel` | not given | yes |  | OK |
| [NSSavePanel.showsHiddenFiles](https://developer.apple.com/documentation/appkit/nssavepanel/showshiddenfiles) | `var showsHiddenFiles: Bool { get set }` | not given | yes, from NSResponder | WindowsController | OK |
| [NSSavePanel.directoryURL](https://developer.apple.com/documentation/appkit/nssavepanel/directoryurl) | `var directoryURL: URL? { get set }` | 10.6 | yes, from NSResponder | WindowsController | OK |
| [NSSavePanel.prompt](https://developer.apple.com/documentation/appkit/nssavepanel/prompt) | `var prompt: String! { get set }` | not given | yes, from NSResponder | AppModel, WindowsController | OK |
| [NSSavePanel.message](https://developer.apple.com/documentation/appkit/nssavepanel/message) | `var message: String! { get set }` | not given | yes, from NSResponder | HostDetailView, HostListView, PartViews and more | OK |
| [NSSavePanel.url](https://developer.apple.com/documentation/appkit/nssavepanel/url) | `var url: URL? { get }` | not given | yes, from NSResponder | AppModel, WindowsController | OK |
| [NSSavePanel.beginSheetModal(for:completionHandler:)](https://developer.apple.com/documentation/appkit/nssavepanel/beginsheetmodal%28for:completionhandler:%29) | `func beginSheetModal(for window: NSWindow, completionHandler handler: @escaping (NSApplication.ModalResponse) -> Void)` | 10.6 | yes, from NSResponder | WindowsController | OK. The closure form; the async one is another overload |
| [NSApplication.ModalResponse.OK](https://developer.apple.com/documentation/appkit/nsapplication/modalresponse/ok) | `static var OK: NSApplication.ModalResponse { get }` | not given | no | WindowsController | OK |

### SwiftUI

| Call | Signature on the page | macOS | Main actor | Name occurs in | Verdict |
|---|---|---|---|---|---|
| [NSHostingController](https://developer.apple.com/documentation/swiftui/nshostingcontroller) | `@MainActor @preconcurrency class NSHostingController<Content> where Content : View` | 10.15 | yes | StatusItemController, WindowsController | OK |
| [NSHostingController.init(rootView:)](https://developer.apple.com/documentation/swiftui/nshostingcontroller/init%28rootview:%29) | `@MainActor @preconcurrency init(rootView: Content)` | 10.15 | yes | StatusItemController, WindowsController | OK |
| [NSHostingController.sizingOptions](https://developer.apple.com/documentation/swiftui/nshostingcontroller/sizingoptions) | `@MainActor @preconcurrency var sizingOptions: NSHostingSizingOptions { get set }` | 13.0 | yes | WindowsController | OK |
| [NSHostingSizingOptions](https://developer.apple.com/documentation/swiftui/nshostingsizingoptions) | `struct NSHostingSizingOptions` | 13.0 | no |  | OK |
| [NSHostingSizingOptions.preferredContentSize](https://developer.apple.com/documentation/swiftui/nshostingsizingoptions/preferredcontentsize) | `static let preferredContentSize: NSHostingSizingOptions` | 13.0 | no | WindowsController | OK. Whether a window follows it is on no page, see the end |
| [View](https://developer.apple.com/documentation/swiftui/view) | `@MainActor @preconcurrency protocol View` | 10.15 | yes | AddHostView, HostDetailView, HostListView and more | OK |
| [ViewBuilder](https://developer.apple.com/documentation/swiftui/viewbuilder) | `@resultBuilder struct ViewBuilder` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [ContentBuilder](https://developer.apple.com/documentation/swiftui/contentbuilder) | `typealias ContentBuilder = ViewBuilder` | 10.15 | no |  | OK |
| [State](https://developer.apple.com/documentation/swiftui/state) | `@frozen @propertyWrapper struct State<Value>` | 10.15 | no | LoginView, PartViews | OK. Replaced by the macro below when Xcode 27 builds |
| [State()](https://developer.apple.com/documentation/swiftui/state%28%29) | `@attached(accessor, names: named(init), named(get), named(set)) @attached(peer, names: prefixed(_), prefixed(__), prefixed($)) macro State()` | 10.15 | no | LoginView, PartViews | OK. A macro since Xcode 27; the stand-in cannot show it. Both uses are `private` with a start value and set in no `init`, the form the page shows |
| [Binding](https://developer.apple.com/documentation/swiftui/binding) | `@frozen @propertyWrapper @dynamicMemberLookup struct Binding<Value>` | 10.15 | no | AddHostView, HostListView, PartViews and more | OK |
| [Binding.init(get:set:)](https://developer.apple.com/documentation/swiftui/binding/init%28get:set:%29) | `@preconcurrency init(get: @escaping @isolated(any) @Sendable () -> Value, set: @escaping @isolated(any) @Sendable (Value) -> Void)` | 10.15 | no | AddHostView, HostListView, PartViews and more | OK. Another overload takes a Transaction; one-argument closures get this one |
| [FocusState](https://developer.apple.com/documentation/swiftui/focusstate) | `@frozen @propertyWrapper struct FocusState<Value> where Value : Hashable` | 12.0 | no | AddHostView, LoginView, PartViews and more | OK |
| [FocusState.init()](https://developer.apple.com/documentation/swiftui/focusstate/init%28%29) | `init() where Value == Bool` | 12.0 | no | AddHostView, LoginView, PartViews and more | OK |
| [FocusState.init()](https://developer.apple.com/documentation/swiftui/focusstate/init%28%29-2v5rw) | `init<T>() where Value == T?, T : Hashable` | 12.0 | no | AddHostView, LoginView, PartViews and more | OK |
| [FocusState.Binding](https://developer.apple.com/documentation/swiftui/focusstate/binding) | `@frozen @propertyWrapper struct Binding` | 12.0 | no | AddHostView, HostListView, PartViews and more | OK |
| [ObservedObject](https://developer.apple.com/documentation/swiftui/observedobject) | `@MainActor @propertyWrapper @preconcurrency @frozen struct ObservedObject<ObjectType> where ObjectType : ObservableObject` | 10.15 | yes | HostDetailView, MacCheckView, PopoverView and more | OK |
| [ObservedObject.Wrapper](https://developer.apple.com/documentation/swiftui/observedobject/wrapper) | `@MainActor @dynamicMemberLookup @preconcurrency @frozen struct Wrapper` | 10.15 | yes |  | OK |
| [Text](https://developer.apple.com/documentation/swiftui/text) | `@frozen struct Text` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [Text.init(_:)](https://developer.apple.com/documentation/swiftui/text/init%28_:%29-9d1g4) | `init<S>(_ content: S) where S : StringProtocol` | 10.15 | no | AddHostView, AppModel, HostDetailView and more | OK |
| [Image.init(systemName:)](https://developer.apple.com/documentation/swiftui/image/init%28systemname:%29) | `init(systemName: String)` | 11.0 | no | PartViews, PopoverView, StatusItemController and more | OK |
| [Divider](https://developer.apple.com/documentation/swiftui/divider) | `nonisolated struct Divider` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, PartViews and more | OK |
| [Spacer](https://developer.apple.com/documentation/swiftui/spacer) | `@frozen struct Spacer` | 10.15 | no | AddHostView, HostListView, KeyChangeView and more | OK |
| [Spacer.init(minLength:)](https://developer.apple.com/documentation/swiftui/spacer/init%28minlength:%29) | `init(minLength: CGFloat? = nil)` | 10.15 | no | AddHostView, HostListView, KeyChangeView and more | OK |
| [HStack.init(alignment:spacing:content:)](https://developer.apple.com/documentation/swiftui/hstack/init%28alignment:spacing:content:%29) | `nonisolated init(alignment: VerticalAlignment = .center, spacing: CGFloat? = nil, @ContentBuilder content: () -> Content)` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, HostListView and more | OK |
| [VStack.init(alignment:spacing:content:)](https://developer.apple.com/documentation/swiftui/vstack/init%28alignment:spacing:content:%29) | `nonisolated init(alignment: HorizontalAlignment = .center, spacing: CGFloat? = nil, @ContentBuilder content: () -> Content)` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, HostListView and more | OK |
| [LazyVStack.init(alignment:spacing:pinnedViews:content:)](https://developer.apple.com/documentation/swiftui/lazyvstack/init%28alignment:spacing:pinnedviews:content:%29) | `nonisolated init(alignment: HorizontalAlignment = .center, spacing: CGFloat? = nil, pinnedViews: PinnedScrollableViews = .init(), @ContentBuilder content: () -> Content)` | 11.0 | no (`nonisolated`) | HostDetailView, HostListView, TunnelViews | OK |
| [ScrollView.init(_:content:)](https://developer.apple.com/documentation/swiftui/scrollview/init%28_:content:%29) | `nonisolated init(_ axes: Axis.Set = .vertical, @ContentBuilder content: () -> Content)` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, PartViews and more | OK |
| [ForEach.init(_:content:)](https://developer.apple.com/documentation/swiftui/foreach/init%28_:content:%29-6if9a) | `init(_ data: Data, @ContentBuilder content: @escaping (Data.Element) -> Content)` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [ForEach.init(_:id:content:)](https://developer.apple.com/documentation/swiftui/foreach/init%28_:id:content:%29-67eeu) | `init(_ data: Data, id: KeyPath<Data.Element, ID>, @ContentBuilder content: @escaping (Data.Element) -> Content)` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [Button.init(action:label:)](https://developer.apple.com/documentation/swiftui/button/init%28action:label:%29) | `@preconcurrency nonisolated init(action: @escaping @MainActor () -> Void, @ContentBuilder label: () -> Label)` | 10.15 | yes | HostDetailView, LoginView, MacCheckView and more | OK |
| [Button.init(_:action:)](https://developer.apple.com/documentation/swiftui/button/init%28_:action:%29-lpm7) | `@preconcurrency nonisolated init<S>(_ title: S, action: @escaping @MainActor () -> Void) where S : StringProtocol` | 10.15 | yes | HostDetailView, LoginView, MacCheckView and more | OK |
| [Menu.init(content:label:)](https://developer.apple.com/documentation/swiftui/menu/init%28content:label:%29) | `nonisolated init(@ContentBuilder content: () -> Content, @ContentBuilder label: () -> Label)` | 11.0 | no (`nonisolated`) | AddHostView, HostDetailView, MainMenu and more | OK |
| [Menu.init(_:content:)](https://developer.apple.com/documentation/swiftui/menu/init%28_:content:%29-7tkrw) | `nonisolated init<S>(_ title: S, @ContentBuilder content: () -> Content) where Label == Text, S : StringProtocol` | 11.0 | no (`nonisolated`) | AddHostView, HostDetailView, MainMenu and more | OK |
| [Picker.init(_:selection:content:)](https://developer.apple.com/documentation/swiftui/picker/init%28_:selection:content:%29-5njtq) | `nonisolated init<S>(_ title: S, selection: Binding<SelectionValue>, @ContentBuilder content: () -> Content) where S : StringProtocol` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, MacCheckView and more | OK |
| [Toggle.init(_:isOn:)](https://developer.apple.com/documentation/swiftui/toggle/init%28_:ison:%29-2qurm) | `nonisolated init<S>(_ title: S, isOn: Binding<Bool>) where S : StringProtocol` | 10.15 | no (`nonisolated`) | PartViews, SettingsView | OK |
| [TextField.init(_:text:)](https://developer.apple.com/documentation/swiftui/textfield/init%28_:text:%29-2laoi) | `nonisolated init<S>(_ title: S, text: Binding<String>) where S : StringProtocol` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, HostListView and more | OK |
| [SecureField.init(_:text:)](https://developer.apple.com/documentation/swiftui/securefield/init%28_:text:%29-6w9bq) | `nonisolated init<S>(_ title: S, text: Binding<String>) where S : StringProtocol` | 10.15 | no (`nonisolated`) | LoginView | OK |
| [ProgressView.init()](https://developer.apple.com/documentation/swiftui/progressview/init%28%29) | `nonisolated init() where Label == EmptyView` | 11.0 | no (`nonisolated`) | WindowView | OK |
| [TimelineView.init(_:content:)](https://developer.apple.com/documentation/swiftui/timelineview/init%28_:content:%29-1mlmj) | `nonisolated init(_ schedule: Schedule, @ContentBuilder content: @escaping (TimelineViewDefaultContext) -> Content)` | 12.0 | no (`nonisolated`) | PopoverView | OK. The older overload is deprecated; the app gets this one |
| [TimelineViewDefaultContext](https://developer.apple.com/documentation/swiftui/timelineviewdefaultcontext) | `typealias TimelineViewDefaultContext = TimelineView<EveryMinuteTimelineSchedule, Never>.Context` | 12.0 | no |  | OK |
| [TimelineSchedule.periodic(from:by:)](https://developer.apple.com/documentation/swiftui/timelineschedule/periodic%28from:by:%29) | `static func periodic(from startDate: Date, by interval: TimeInterval) -> PeriodicTimelineSchedule` | 12.0 | no | PopoverView | OK |
| [RoundedRectangle.init(cornerRadius:style:)](https://developer.apple.com/documentation/swiftui/roundedrectangle/init%28cornerradius:style:%29) | `init(cornerRadius: CGFloat, style: RoundedCornerStyle = .continuous)` | 10.15 | no | PartViews, PortFormView | OK |
| [Rectangle](https://developer.apple.com/documentation/swiftui/rectangle) | `@frozen struct Rectangle` | 10.15 | no | PartViews | OK |
| [Color](https://developer.apple.com/documentation/swiftui/color) | `@frozen struct Color` | 10.15 | no | HostDetailView, PartViews, PopoverView and more | OK |
| [Color.opacity(_:)](https://developer.apple.com/documentation/swiftui/color/opacity%28_:%29) | `func opacity(_ opacity: Double) -> Color` | 10.15 | no | PartViews, PopoverView, PortFormView and more | OK |
| [Color.primary](https://developer.apple.com/documentation/swiftui/color/primary) | `static let primary: Color` | 10.15 | no | HostDetailView, PartViews, PortFormView | OK |
| [Color.orange](https://developer.apple.com/documentation/swiftui/color/orange) | `static let orange: Color` | 10.15 | no | PartViews, PortFormView | OK |
| [Color.clear](https://developer.apple.com/documentation/swiftui/color/clear) | `static let clear: Color` | 10.15 | no | PartViews, TunnelViews | OK |
| [Font.subheadline](https://developer.apple.com/documentation/swiftui/font/subheadline) | `static let subheadline: Font` | 10.15 | no | HostDetailView, HostListView, LoginView and more | OK |
| [Font.headline](https://developer.apple.com/documentation/swiftui/font/headline) | `static let headline: Font` | 10.15 | no | WindowView | OK |
| [Font.caption](https://developer.apple.com/documentation/swiftui/font/caption) | `static let caption: Font` | 10.15 | no | PartViews, TunnelViews | OK |
| [Font.monospaced()](https://developer.apple.com/documentation/swiftui/font/monospaced%28%29) | `func monospaced() -> Font` | 12.0 | no | PartViews, WindowView | OK |
| [Font.weight(_:)](https://developer.apple.com/documentation/swiftui/font/weight%28_:%29) | `func weight(_ weight: Font.Weight) -> Font` | 10.15 | no | PartViews, TunnelViews | OK |
| [KeyboardShortcut](https://developer.apple.com/documentation/swiftui/keyboardshortcut) | `struct KeyboardShortcut` | 11.0 | no | HostDetailView, PartViews | OK |
| [KeyboardShortcut.defaultAction](https://developer.apple.com/documentation/swiftui/keyboardshortcut/defaultaction) | `static let defaultAction: KeyboardShortcut` | 11.0 | no | HostDetailView, LoginView, PartViews and more | OK |
| [KeyboardShortcut.cancelAction](https://developer.apple.com/documentation/swiftui/keyboardshortcut/cancelaction) | `static let cancelAction: KeyboardShortcut` | 11.0 | no | PartViews, PortFormView | OK |
| [Text.font(_:)](https://developer.apple.com/documentation/swiftui/text/font%28_:%29) | `nonisolated func font(_ font: Font?) -> Text` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, LoginView and more | OK |
| [Text.fontWeight(_:)](https://developer.apple.com/documentation/swiftui/text/fontweight%28_:%29) | `nonisolated func fontWeight(_ weight: Font.Weight?) -> Text` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, MacCheckView and more | OK |
| [Text.monospacedDigit()](https://developer.apple.com/documentation/swiftui/text/monospaceddigit%28%29) | `nonisolated func monospacedDigit() -> Text` | 12.0 | no (`nonisolated`) | AddHostView, HostDetailView, PopoverView and more | OK |
| [AccessibilityTraits.isHeader](https://developer.apple.com/documentation/swiftui/accessibilitytraits/isheader) | `static let isHeader: AccessibilityTraits` | 10.15 | no | HostDetailView, PartViews, SettingsView and more | OK |
| [AccessibilityChildBehavior.combine](https://developer.apple.com/documentation/swiftui/accessibilitychildbehavior/combine) | `static let combine: AccessibilityChildBehavior` | 10.15 | no | HostDetailView, TunnelViews, WindowView | OK |
| [PrimitiveButtonStyle.link](https://developer.apple.com/documentation/swiftui/primitivebuttonstyle/link) | `@MainActor @preconcurrency static var link: LinkButtonStyle { get }` | 10.15 | yes | HostDetailView | OK |
| [PrimitiveButtonStyle.plain](https://developer.apple.com/documentation/swiftui/primitivebuttonstyle/plain) | `@MainActor @preconcurrency static var plain: PlainButtonStyle { get }` | 10.15 | yes | PartViews | OK |
| [PrimitiveButtonStyle.borderless](https://developer.apple.com/documentation/swiftui/primitivebuttonstyle/borderless) | `nonisolated static var borderless: BorderlessButtonStyle { get }` | 10.15 | no (`nonisolated`) | HostDetailView, PartViews, PopoverView | OK |
| [MenuStyle.button](https://developer.apple.com/documentation/swiftui/menustyle/button) | `nonisolated static var button: ButtonMenuStyle { get }` | 13.0 | no (`nonisolated`) | MacCheckView, PartViews, PopoverView and more | OK |
| [PickerStyle.menu](https://developer.apple.com/documentation/swiftui/pickerstyle/menu) | `static var menu: MenuPickerStyle { get }` | 11.0 | no | AddHostView, HostDetailView, MainMenu and more | OK |
| [PickerStyle.segmented](https://developer.apple.com/documentation/swiftui/pickerstyle/segmented) | `static var segmented: SegmentedPickerStyle { get }` | 10.15 | no | HostDetailView, MacCheckView | OK |
| [TextSelectability.enabled](https://developer.apple.com/documentation/swiftui/textselectability/enabled) | `static var enabled: EnabledTextSelectability { get }` | 12.0 | no | OpenAtLogin, PartViews, WindowView | OK |
| [ControlSize.small](https://developer.apple.com/documentation/swiftui/controlsize/small) | `case small` | 10.15 | no | PartViews, WindowView | OK |
| [View.frame(width:height:alignment:)](https://developer.apple.com/documentation/swiftui/view/frame%28width:height:alignment:%29) | `nonisolated func frame(width: CGFloat? = nil, height: CGFloat? = nil, alignment: Alignment = .center) -> some View` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, HostListView and more | OK |
| [View.frame(minWidth:idealWidth:maxWidth:minHeight:idealHeight:maxHeight:alignment:)](https://developer.apple.com/documentation/swiftui/view/frame%28minwidth:idealwidth:maxwidth:minheight:idealheight:maxheight:alignment:%29) | `nonisolated func frame(minWidth: CGFloat? = nil, idealWidth: CGFloat? = nil, maxWidth: CGFloat? = nil, minHeight: CGFloat? = nil, idealHeight: CGFloat? = nil, maxHeight: CGFloat? = nil, alignment: Alignment = .center) -> some View` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, HostListView and more | OK |
| [View.padding(_:_:)](https://developer.apple.com/documentation/swiftui/view/padding%28_:_:%29) | `nonisolated func padding(_ edges: Edge.Set = .all, _ length: CGFloat? = nil) -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, MacCheckView and more | OK |
| [View.padding(_:)](https://developer.apple.com/documentation/swiftui/view/padding%28_:%29-68shk) | `nonisolated func padding(_ length: CGFloat) -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, MacCheckView and more | OK |
| [View.background(_:ignoresSafeAreaEdges:)](https://developer.apple.com/documentation/swiftui/view/background%28_:ignoressafeareaedges:%29) | `nonisolated func background<S>(_ style: S, ignoresSafeAreaEdges edges: Edge.Set = .all) -> some View where S : ShapeStyle` | 12.0 | no (`nonisolated`) | PartViews, PopoverView, PortFormView and more | OK |
| [View.background(_:in:fillStyle:)](https://developer.apple.com/documentation/swiftui/view/background%28_:in:fillstyle:%29) | `nonisolated func background<S, T>(_ style: S, in shape: T, fillStyle: FillStyle = FillStyle()) -> some View where S : ShapeStyle, T : InsettableShape` | 12.0 | no (`nonisolated`) | PartViews, PopoverView, PortFormView and more | OK |
| [View.foregroundStyle(_:)](https://developer.apple.com/documentation/swiftui/view/foregroundstyle%28_:%29) | `nonisolated func foregroundStyle<S>(_ style: S) -> some View where S : ShapeStyle` | 12.0 | no (`nonisolated`) | HostDetailView, HostListView, LoginView and more | OK |
| [View.fixedSize()](https://developer.apple.com/documentation/swiftui/view/fixedsize%28%29) | `nonisolated func fixedSize() -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, MacCheckView and more | OK |
| [View.fixedSize(horizontal:vertical:)](https://developer.apple.com/documentation/swiftui/view/fixedsize%28horizontal:vertical:%29) | `nonisolated func fixedSize(horizontal: Bool, vertical: Bool) -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, MacCheckView and more | OK |
| [View.font(_:)](https://developer.apple.com/documentation/swiftui/view/font%28_:%29) | `nonisolated func font(_ font: Font?) -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, LoginView and more | OK |
| [View.fontWeight(_:)](https://developer.apple.com/documentation/swiftui/view/fontweight%28_:%29) | `nonisolated func fontWeight(_ weight: Font.Weight?) -> some View` | 13.0 | no (`nonisolated`) | HostDetailView, HostListView, MacCheckView and more | OK |
| [View.monospacedDigit()](https://developer.apple.com/documentation/swiftui/view/monospaceddigit%28%29) | `nonisolated func monospacedDigit() -> some View` | 12.0 | no (`nonisolated`) | AddHostView, HostDetailView, PopoverView and more | OK |
| [View.lineLimit(_:)](https://developer.apple.com/documentation/swiftui/view/linelimit%28_:%29-513mb) | `nonisolated func lineLimit(_ number: Int?) -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, PartViews and more | OK |
| [View.truncationMode(_:)](https://developer.apple.com/documentation/swiftui/view/truncationmode%28_:%29) | `nonisolated func truncationMode(_ mode: Text.TruncationMode) -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, HostListView, SettingsView and more | OK |
| [View.multilineTextAlignment(_:)](https://developer.apple.com/documentation/swiftui/view/multilinetextalignment%28_:%29) | `nonisolated func multilineTextAlignment(_ alignment: TextAlignment) -> some View` | 10.15 | no (`nonisolated`) | PartViews | OK |
| [View.textSelection(_:)](https://developer.apple.com/documentation/swiftui/view/textselection%28_:%29) | `nonisolated func textSelection<S>(_ selectability: S) -> some View where S : TextSelectability` | 12.0 | no (`nonisolated`) | PartViews, WindowView | OK |
| [View.help(_:)](https://developer.apple.com/documentation/swiftui/view/help%28_:%29-6oiyb) | `nonisolated func help<S>(_ text: S) -> some View where S : StringProtocol` | 11.0 | no (`nonisolated`) | HostDetailView, HostListView, PartViews and more | OK |
| [View.accessibilityLabel(_:)](https://developer.apple.com/documentation/swiftui/view/accessibilitylabel%28_:%29-1d7jv) | `nonisolated func accessibilityLabel<S>(_ label: S) -> ModifiedContent<Self, AccessibilityAttachmentModifier> where S : StringProtocol` | 11.0 | no (`nonisolated`) | AddHostView, HostDetailView, HostListView and more | OK |
| [View.accessibilityHint(_:)](https://developer.apple.com/documentation/swiftui/view/accessibilityhint%28_:%29-6gek2) | `nonisolated func accessibilityHint<S>(_ hint: S) -> ModifiedContent<Self, AccessibilityAttachmentModifier> where S : StringProtocol` | 11.0 | no (`nonisolated`) | AddHostView, LoginView, PartViews and more | OK |
| [View.accessibilityHidden(_:)](https://developer.apple.com/documentation/swiftui/view/accessibilityhidden%28_:%29) | `nonisolated func accessibilityHidden(_ hidden: Bool) -> ModifiedContent<Self, AccessibilityAttachmentModifier>` | 11.0 | no (`nonisolated`) | AddHostView, LoginView, PartViews and more | OK |
| [View.accessibilityAddTraits(_:)](https://developer.apple.com/documentation/swiftui/view/accessibilityaddtraits%28_:%29) | `nonisolated func accessibilityAddTraits(_ traits: AccessibilityTraits) -> ModifiedContent<Self, AccessibilityAttachmentModifier>` | 11.0 | no (`nonisolated`) | HostDetailView, PartViews, SettingsView and more | OK |
| [View.accessibilityElement(children:)](https://developer.apple.com/documentation/swiftui/view/accessibilityelement%28children:%29) | `nonisolated func accessibilityElement(children: AccessibilityChildBehavior = .ignore) -> some View` | 10.15 | no (`nonisolated`) | HostDetailView, TunnelViews, WindowView | OK |
| [View.keyboardShortcut(_:)](https://developer.apple.com/documentation/swiftui/view/keyboardshortcut%28_:%29) | `nonisolated func keyboardShortcut(_ shortcut: KeyboardShortcut) -> some View` | 11.0 | no (`nonisolated`) | HostDetailView, LoginView, PartViews and more | OK |
| [View.keyboardShortcut(_:)](https://developer.apple.com/documentation/swiftui/view/keyboardshortcut%28_:%29-3vjx6) | `nonisolated func keyboardShortcut(_ shortcut: KeyboardShortcut?) -> some View` | 12.3 | no (`nonisolated`) | HostDetailView, LoginView, PartViews and more | OK |
| [View.buttonStyle(_:)](https://developer.apple.com/documentation/swiftui/view/buttonstyle%28_:%29) | `nonisolated func buttonStyle<S>(_ style: S) -> some View where S : ButtonStyle` | 10.15 | no (`nonisolated`) | HostDetailView, PartViews, PopoverView | OK |
| [View.buttonStyle(_:)](https://developer.apple.com/documentation/swiftui/view/buttonstyle%28_:%29-66fbx) | `nonisolated func buttonStyle<S>(_ style: S) -> some View where S : PrimitiveButtonStyle` | 10.15 | no (`nonisolated`) | HostDetailView, PartViews, PopoverView | OK |
| [View.menuStyle(_:)](https://developer.apple.com/documentation/swiftui/view/menustyle%28_:%29) | `nonisolated func menuStyle<S>(_ style: S) -> some View where S : MenuStyle` | 11.0 | no (`nonisolated`) | PartViews, PopoverView | OK |
| [View.menuIndicator(_:)](https://developer.apple.com/documentation/swiftui/view/menuindicator%28_:%29) | `nonisolated func menuIndicator(_ visibility: Visibility) -> some View` | 12.0 | no (`nonisolated`) | PartViews, PopoverView | OK |
| [View.pickerStyle(_:)](https://developer.apple.com/documentation/swiftui/view/pickerstyle%28_:%29) | `nonisolated func pickerStyle<S>(_ style: S) -> some View where S : PickerStyle` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, MacCheckView and more | OK |
| [View.labelsHidden()](https://developer.apple.com/documentation/swiftui/view/labelshidden%28%29) | `nonisolated func labelsHidden() -> some View` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, SettingsView and more | OK |
| [View.controlSize(_:)](https://developer.apple.com/documentation/swiftui/view/controlsize%28_:%29) | `nonisolated func controlSize(_ controlSize: ControlSize) -> some View` | 10.15 | no (`nonisolated`) | PartViews, WindowView | OK |
| [View.contentShape(_:eoFill:)](https://developer.apple.com/documentation/swiftui/view/contentshape%28_:eofill:%29) | `nonisolated func contentShape<S>(_ shape: S, eoFill: Bool = false) -> some View where S : Shape` | 10.15 | no (`nonisolated`) | PartViews | OK |
| [View.onHover(perform:)](https://developer.apple.com/documentation/swiftui/view/onhover%28perform:%29) | `nonisolated func onHover(perform action: @escaping (Bool) -> Void) -> some View` | 10.15 | no (`nonisolated`) | PartViews | OK |
| [View.onAppear(perform:)](https://developer.apple.com/documentation/swiftui/view/onappear%28perform:%29) | `nonisolated func onAppear(perform action: (() -> Void)? = nil) -> some View` | 10.15 | no (`nonisolated`) | AddHostView, LoginView, PartViews and more | OK |
| [View.disabled(_:)](https://developer.apple.com/documentation/swiftui/view/disabled%28_:%29) | `nonisolated func disabled(_ disabled: Bool) -> some View` | 10.15 | no (`nonisolated`) | AddHostView, LoginView, MacCheckView and more | OK |
| [View.focused(_:)](https://developer.apple.com/documentation/swiftui/view/focused%28_:%29) | `nonisolated func focused(_ condition: FocusState<Bool>.Binding) -> some View` | 12.0 | no (`nonisolated`) | AddHostView, LoginView, PartViews and more | OK |
| [View.focused(_:equals:)](https://developer.apple.com/documentation/swiftui/view/focused%28_:equals:%29) | `nonisolated func focused<Value>(_ binding: FocusState<Value>.Binding, equals value: Value) -> some View where Value : Hashable` | 12.0 | no (`nonisolated`) | AddHostView, LoginView, PartViews and more | OK |
| [View.layoutPriority(_:)](https://developer.apple.com/documentation/swiftui/view/layoutpriority%28_:%29) | `nonisolated func layoutPriority(_ value: Double) -> some View` | 10.15 | no (`nonisolated`) | HostListView | OK |
| [View.tag(_:includeOptional:)](https://developer.apple.com/documentation/swiftui/view/tag%28_:includeoptional:%29) | `nonisolated func tag<V>(_ tag: V, includeOptional: Bool = true) -> some View where V : Hashable` | 10.15 | no (`nonisolated`) | AddHostView, HostDetailView, MacCheckView and more | OK |
| [View.id(_:)](https://developer.apple.com/documentation/swiftui/view/id%28_:%29) | `nonisolated func id<ID>(_ id: ID) -> some View where ID : Hashable` | 10.15 | no (`nonisolated`) | AppModel, HostDetailView, HostListView and more | OK |
| [View.defaultScrollAnchor(_:)](https://developer.apple.com/documentation/swiftui/view/defaultscrollanchor%28_:%29) | `nonisolated func defaultScrollAnchor(_ anchor: UnitPoint?) -> some View` | 14.0 | no (`nonisolated`) | PartViews | OK |
| [Color.secondary](https://developer.apple.com/documentation/swiftui/color/secondary) | `static let secondary: Color` | 10.15 | no | HostDetailView, HostListView, LoginView and more | OK |
| [Color.red](https://developer.apple.com/documentation/swiftui/color/red) | `static let red: Color` | 10.15 | no | PartViews | OK |
| [Color.green](https://developer.apple.com/documentation/swiftui/color/green) | `static let green: Color` | 10.15 | no | PartViews | OK |
| [Color.yellow](https://developer.apple.com/documentation/swiftui/color/yellow) | `static let yellow: Color` | 10.15 | no | PopoverView, WindowView | OK |
| [Font.body](https://developer.apple.com/documentation/swiftui/font/body) | `static let body: Font` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [Font.Weight.semibold](https://developer.apple.com/documentation/swiftui/font/weight/semibold) | `static let semibold: Font.Weight` | 10.15 | no | HostDetailView, MacCheckView, PartViews and more | OK |
| [Font.Weight.medium](https://developer.apple.com/documentation/swiftui/font/weight/medium) | `static let medium: Font.Weight` | 10.15 | no | HostDetailView, HostListView, TunnelViews | OK |
| [EmptyView](https://developer.apple.com/documentation/swiftui/emptyview) | `@frozen nonisolated struct EmptyView` | 10.15 | no (`nonisolated`) | AddHostView | OK |
| [HorizontalAlignment.leading](https://developer.apple.com/documentation/swiftui/horizontalalignment/leading) | `static let leading: HorizontalAlignment` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [VerticalAlignment.firstTextBaseline](https://developer.apple.com/documentation/swiftui/verticalalignment/firsttextbaseline) | `static let firstTextBaseline: VerticalAlignment` | 10.15 | no | HostDetailView, MacCheckView, PartViews and more | OK |
| [VerticalAlignment.top](https://developer.apple.com/documentation/swiftui/verticalalignment/top) | `static let top: VerticalAlignment` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [Alignment.leading](https://developer.apple.com/documentation/swiftui/alignment/leading) | `static let leading: Alignment` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [Alignment.trailing](https://developer.apple.com/documentation/swiftui/alignment/trailing) | `static let trailing: Alignment` | 10.15 | no | HostDetailView, QuitView, TunnelViews | OK |
| [TextAlignment.leading](https://developer.apple.com/documentation/swiftui/textalignment/leading) | `case leading` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [TextAlignment.center](https://developer.apple.com/documentation/swiftui/textalignment/center) | `case center` | 10.15 | no | PartViews, WindowsController | OK |
| [Text.TruncationMode.middle](https://developer.apple.com/documentation/swiftui/text/truncationmode/middle) | `case middle` | 10.15 | no | HostDetailView, HostListView, SettingsView and more | OK |
| [Visibility.hidden](https://developer.apple.com/documentation/swiftui/visibility/hidden) | `case hidden` | 12.0 | no | PartViews, PopoverView, SettingsView and more | OK |
| [UnitPoint.bottom](https://developer.apple.com/documentation/swiftui/unitpoint/bottom) | `static let bottom: UnitPoint` | 10.15 | no | HostDetailView, HostListView, PartViews and more | OK |
| [Edge.Set.horizontal](https://developer.apple.com/documentation/swiftui/edge/set/horizontal) | `static let horizontal: Edge.Set` | 10.15 | no | HostDetailView, MacCheckView, PartViews and more | OK |
| [Edge.Set.vertical](https://developer.apple.com/documentation/swiftui/edge/set/vertical) | `static let vertical: Edge.Set` | 10.15 | no | HostDetailView, HostListView, MacCheckView and more | OK |
| [Edge.Set.top](https://developer.apple.com/documentation/swiftui/edge/set/top) | `static let top: Edge.Set` | 10.15 | no | AddHostView, HostDetailView, HostListView and more | OK |
| [Edge.Set.bottom](https://developer.apple.com/documentation/swiftui/edge/set/bottom) | `static let bottom: Edge.Set` | 10.15 | no | HostDetailView, HostListView, PartViews and more | OK |
| [HierarchicalShapeStyle.secondary](https://developer.apple.com/documentation/swiftui/hierarchicalshapestyle/secondary) | `static let secondary: HierarchicalShapeStyle` | 12.0 | no | HostDetailView, HostListView, LoginView and more | OK |
| [ShapeStyle.secondary](https://developer.apple.com/documentation/swiftui/shapestyle/secondary-swift.type.property) | `static var secondary: HierarchicalShapeStyle { get }` | 12.0 | no | HostDetailView, HostListView, LoginView and more | OK |

### Network

| Call | Signature on the page | macOS | Main actor | Name occurs in | Verdict |
|---|---|---|---|---|---|
| [NWPathMonitor](https://developer.apple.com/documentation/network/nwpathmonitor) | `final class NWPathMonitor` | 10.14 | no | SystemEvents | OK |
| [NWPathMonitor.init()](https://developer.apple.com/documentation/network/nwpathmonitor/init%28%29) | `init()` | 10.14 | no | SystemEvents | OK |
| [NWPathMonitor.pathUpdateHandler](https://developer.apple.com/documentation/network/nwpathmonitor/pathupdatehandler) | `@preconcurrency final var pathUpdateHandler: (@Sendable (NWPath) -> Void)? { get set }` | 10.14 | no | SystemEvents | OK |
| [NWPathMonitor.start(queue:)](https://developer.apple.com/documentation/network/nwpathmonitor/start%28queue:%29) | `final func start(queue: DispatchQueue)` | 10.14 | no | SystemEvents | OK |
| [NWPath](https://developer.apple.com/documentation/network/nwpath) | `struct NWPath` | 10.14 | no |  | OK |

### ServiceManagement

| Call | Signature on the page | macOS | Main actor | Name occurs in | Verdict |
|---|---|---|---|---|---|
| [SMAppService](https://developer.apple.com/documentation/servicemanagement/smappservice) | `class SMAppService` | 13.0 | no | OpenAtLogin | OK |
| [SMAppService.mainApp](https://developer.apple.com/documentation/servicemanagement/smappservice/mainapp) | `class var mainApp: SMAppService { get }` | 13.0 | no | OpenAtLogin | OK |
| [SMAppService.status](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.property) | `var status: SMAppService.Status { get }` | 13.0 | no | AppModel, HostDetailView, HostListView and more | OK |
| [SMAppService.Status](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.enum) | `enum Status` | 10.6 | no |  | OK |
| [SMAppService.register()](https://developer.apple.com/documentation/servicemanagement/smappservice/register%28%29) | `func register() throws` | 13.0 | no | OpenAtLogin | OK |
| [SMAppService.unregister()](https://developer.apple.com/documentation/servicemanagement/smappservice/unregister%28%29) | `func unregister() throws` | 13.0 | no | OpenAtLogin | OK. There is an async form too; plain code gets this one |
| [SMAppService.openSystemSettingsLoginItems()](https://developer.apple.com/documentation/servicemanagement/smappservice/opensystemsettingsloginitems%28%29) | `class func openSystemSettingsLoginItems()` | 13.0 | no | OpenAtLogin | OK |
| [SMAppService.Status.enabled](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.enum/enabled) | `case enabled` | 10.6 | no | OpenAtLogin, PartViews, WindowView | OK |
| [SMAppService.Status.notRegistered](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.enum/notregistered) | `case notRegistered` | 10.6 | no | OpenAtLogin | OK |
| [SMAppService.Status.notFound](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.enum/notfound) | `case notFound` | 10.6 | no | OpenAtLogin | OK |
| [SMAppService.Status.requiresApproval](https://developer.apple.com/documentation/servicemanagement/smappservice/status-swift.enum/requiresapproval) | `case requiresApproval` | 10.6 | no | OpenAtLogin | OK |

### Combine

| Call | Signature on the page | macOS | Main actor | Name occurs in | Verdict |
|---|---|---|---|---|---|
| [ObservableObject](https://developer.apple.com/documentation/combine/observableobject) | `protocol ObservableObject : AnyObject` | 10.15 | no | AppModel | OK |
| [Published](https://developer.apple.com/documentation/combine/published) | `@propertyWrapper struct Published<Value>` | 10.15 | no | AppModel | OK |

### Foundation

| Call | Signature on the page | macOS | Main actor | Name occurs in | Verdict |
|---|---|---|---|---|---|
| [NotificationCenter.addObserver(_:selector:name:object:)](https://developer.apple.com/documentation/foundation/notificationcenter/addobserver%28_:selector:name:object:%29) | `func addObserver(_ observer: Any, selector aSelector: Selector, name aName: NSNotification.Name?, object anObject: Any?)` | 10.0 | no | SystemEvents | OK |
| [Bundle.main](https://developer.apple.com/documentation/foundation/bundle/main) | `class var main: Bundle { get }` | 10.0 | no | AppModel, ForwardPortApp, HostDetail and more | OK |
| [Bundle.resourceURL](https://developer.apple.com/documentation/foundation/bundle/resourceurl) | `var resourceURL: URL? { get }` | 10.6 | no | AppModel | OK |
| [Bundle.bundleURL](https://developer.apple.com/documentation/foundation/bundle/bundleurl) | `var bundleURL: URL { get }` | 10.6 | no | AppModel | OK |
| [Bundle.bundleIdentifier](https://developer.apple.com/documentation/foundation/bundle/bundleidentifier) | `var bundleIdentifier: String? { get }` | 10.0 | no | AppModel | OK |
| [Bundle.object(forInfoDictionaryKey:)](https://developer.apple.com/documentation/foundation/bundle/object%28forinfodictionarykey:%29) | `func object(forInfoDictionaryKey key: String) -> Any?` | 10.0 | no | AppModel, DaemonAction, DaemonState and more | OK |
| [ProcessInfo.environment](https://developer.apple.com/documentation/foundation/processinfo/environment) | `var environment: [String : String] { get }` | 10.0 | no | AppModel, DaemonClient, DaemonStarter and more | OK |
| [ProcessInfo.systemUptime](https://developer.apple.com/documentation/foundation/processinfo/systemuptime) | `var systemUptime: TimeInterval { get }` | 10.6 | no | AppModel, DaemonClient, LineSocket and more | OK |
| [NSHomeDirectory()](https://developer.apple.com/documentation/foundation/nshomedirectory%28%29) | `func NSHomeDirectory() -> String` | 10.0 | no | AppModel | OK |
| [FileManager.homeDirectoryForCurrentUser](https://developer.apple.com/documentation/foundation/filemanager/homedirectoryforcurrentuser) | `var homeDirectoryForCurrentUser: URL { get }` | 10.12 | no | WindowsController | OK |
| [URL.appendingPathComponent(_:isDirectory:)](https://developer.apple.com/documentation/foundation/url/appendingpathcomponent%28_:isdirectory:%29) | `func appendingPathComponent(_ pathComponent: String, isDirectory: Bool) -> URL` | 10.10 | no | DaemonPlace, MacCheck, SampleData and more | OK. Deprecated in macOS 27.3; no warning while the target is macOS 15 |
| [Thread.detachNewThread(_:)](https://developer.apple.com/documentation/foundation/thread/detachnewthread%28_:%29) | `class func detachNewThread(_ block: @escaping @Sendable () -> Void)` | 10.12 | no | DaemonClient, DaemonStarter | OK |
| [Thread.sleep(forTimeInterval:)](https://developer.apple.com/documentation/foundation/thread/sleep%28fortimeinterval:%29) | `class func sleep(forTimeInterval ti: TimeInterval)` | 10.0 | no | AppModel, DaemonClient, MacCheck | OK |
| [NSLocking.withLock(_:)](https://developer.apple.com/documentation/foundation/nslocking/withlock%28_:%29) | `func withLock<R>(_ body: () throws -> R) rethrows -> R` | 10.10 | no | DaemonClient, DaemonStarter | OK |
| [FileHandle.init(fileDescriptor:closeOnDealloc:)](https://developer.apple.com/documentation/foundation/filehandle/init%28filedescriptor:closeondealloc:%29) | `init(fileDescriptor fd: Int32, closeOnDealloc closeopt: Bool)` | 10.0 | no | DaemonStarter | OK |
| [FileHandle.readToEnd()](https://developer.apple.com/documentation/foundation/filehandle/readtoend%28%29) | `func readToEnd() throws -> Data?` | 10.15.4 | no | DaemonStarter | OK |
| [NSRectEdge.minY](https://developer.apple.com/documentation/foundation/nsrectedge/miny) | `case minY` | 10.0 | no | StatusItemController | OK. Stand-in fixed: it was a CoreGraphics type |
| [URL.init(string:)](https://developer.apple.com/documentation/foundation/url/init%28string:%29) | `init?(string: String)` | 10.10 | no | AppModel, DaemonPlace, MacCheck and more | OK |
| [URL.path](https://developer.apple.com/documentation/foundation/url/path) | `var path: String { get }` | 10.10 | no | AddHostWindow, DaemonAction, DaemonClient and more | OK. Deprecated in macOS 27.3; no warning while the target is macOS 15 |
| [Date.now](https://developer.apple.com/documentation/foundation/date/now) | `@backDeployed(before: macOS 12, iOS 15, tvOS 15, watchOS 8) static var now: Date { get }` | 10.10 | no | AppModel, DaemonClient, HostDetail and more | OK |
| [NSError.code](https://developer.apple.com/documentation/foundation/nserror/code) | `var code: Int { get }` | 10.0 | no | DaemonClient, DaemonStarter, HostDetail and more | OK |

### Swift

| Call | Signature on the page | macOS | Main actor | Name occurs in | Verdict |
|---|---|---|---|---|---|
| [Task.sleep(for:tolerance:clock:)](https://developer.apple.com/documentation/swift/task/sleep%28for:tolerance:clock:%29) | `static func sleep<C>(for duration: C.Instant.Duration, tolerance: C.Instant.Duration? = nil, clock: C = .continuous) async throws where C : Clock` | 13.0 | no | AppModel, DaemonClient, MacCheck | OK |
| [AsyncStream.makeStream(of:bufferingPolicy:)](https://developer.apple.com/documentation/swift/asyncstream/makestream%28of:bufferingpolicy:%29) | `@backDeployed(before: macOS 14.0, iOS 17.0, watchOS 10.0, tvOS 17.0) static func makeStream(of elementType: Element.Type = Element.self, bufferingPolicy limit: AsyncStream<Element>.Continuation.BufferingPolicy = .unbounded) -> (stream: AsyncStream<Element>, continuation: AsyncStream<Element>.Continuation)` | 10.15 | no | DaemonClient | OK |
| [MainActor](https://developer.apple.com/documentation/swift/mainactor) | `@globalActor final actor MainActor` | 10.15 | no | AppModel, ForwardPortApp, MainMenu and more | OK |
| [withExtendedLifetime(_:_:)](https://developer.apple.com/documentation/swift/withextendedlifetime%28_:_:%29-59dz3) | `func withExtendedLifetime<T, E, Result>(_ x: borrowing T, _ body: (borrowing T) throws(E) -> Result) throws(E) -> Result where E : Error, T : ~Copyable, T : ~Escapable, Result : ~Copyable` | 10.10 | no | ForwardPortApp | OK |
| [Task.init(name:priority:operation:)](https://developer.apple.com/documentation/swift/task/init%28name:priority:operation:%29-2dll5) | `@discardableResult init(name: String? = nil, priority: TaskPriority? = nil, operation: sending @escaping @isolated(any) () async -> Success)` | 10.15 | no | AppModel, SystemEvents | OK |

## `#if canImport(Darwin)` in ForwardPortCore

Apple has no pages with Swift signatures for these, so they were compared with [Apple's kernel sources](https://github.com/apple-oss-distributions/xnu) and the `spawn.h` and `string.h` of a public copy of the macOS 26.5 SDK.

| Call | In the header | Verdict |
|---|---|---|
| `socket`, `SOCK_STREAM`, `AF_UNIX` | plain numbers, so `Int32` in Swift | OK, no `.rawValue` needed as on Linux |
| `setsockopt` with `SO_NOSIGPIPE` | `0x1022`, macOS only | OK |
| `sockaddr_un` | `sun_len`, `sun_family`, `sun_path[104]` | OK, the code asks for the size and does not assume 108 |
| `shutdown` with `SHUT_RDWR` | `2` | OK |
| `fcntl` with `F_SETFD`, `FD_CLOEXEC` | `2`, `1` | OK |
| `posix_spawnattr_t`, `posix_spawn_file_actions_t` | `void *` | OK, optional in Swift, as the code has them |
| `POSIX_SPAWN_SETSID`, `POSIX_SPAWN_CLOEXEC_DEFAULT`, `POSIX_SPAWN_SETSIGMASK` | `0x0400`, `0x4000`, `0x0008` | OK, together `0x4408`, which fits the `Int16` of `setflags` |
| `posix_spawn`, `strdup` | no nullability marks on the lists | OK, lists of optional pointers |

`swift test` for ForwardPortCore passes in Swift 6.0 and in 6.4.4, the version in Xcode 27.3, both on Linux.

## Package.swift, Info.plist and the scripts

| What | Verdict |
|---|---|
| `// swift-tools-version: 6.0`, `.macOS(.v15)`, [`.swiftLanguageMode`](https://developer.apple.com/documentation/packagedescription/swiftsetting/swiftlanguagemode%28_:_:%29) | OK. Read by Swift 6.4.4 on Linux |
| No `products`: `--product ForwardPort` | OK. Tried on Linux with a dummy app target: Swift makes the product itself |
| `swift build --show-bin-path` | OK. Swift 6.4 builds with another engine by default and puts the program elsewhere; the script asks for the place |
| [`LSUIElement`](https://developer.apple.com/documentation/bundleresources/information-property-list/lsuielement) | OK, a boolean |
| [`NSLocalNetworkUsageDescription`](https://developer.apple.com/documentation/bundleresources/information-property-list/nslocalnetworkusagedescription) | OK. `NSBonjourServices` is only for Bonjour. The app answers for `fwd` too ([TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)), which also asks for a real certificate instead of ad hoc signing |
| [`CFBundleIdentifier`](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleidentifier), [`CFBundleVersion`](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleversion) | OK. One integer is allowed as a version |
| `SMAppService.mainApp` | Needs no key in Info.plist. No page says so in words; the page of `register()` names none |
| `NSPrincipalClass` | Not needed: `main()` starts `NSApplication` itself |
| `macos/fwd-install-app`, `macos/mac-check.sh` | Both parse in Bash 3.2.57. `fwd-install-app` ran twice from start to end there, with stand-ins for the Mac's tools. No option that only GNU has: `readlink -f` (macOS 12.3), `plutil ... raw` (macOS 12), `mktemp -d`, `pgrep -U -f`, `ps -o command= -p`, `sed -E -f`, `id -F` are all fine. The bracket patterns were read against Apple's own `sed` source |

## Not confirmed on any page

1. **The size of the windows.** `content.view.fittingSize` with only `.preferredContentSize`: one page says this option creates constraints for the ideal size, [another](https://developer.apple.com/documentation/swiftui/nshostingcontroller/sizingoptions) that constraints are only made when the window uses Auto Layout already. No page says that a window follows its content's preferred size later. If a window opens tiny or cut off, use `content.sizeThatFits(in:)` in `WindowsController.open` for the first size.
2. What `@State` turns into. The page shows only the outside of the macro.
3. Whether the Command Line Tools without Xcode have the macros of SwiftUI. `fwd-install-app` uses Xcode when it is at `/Applications/Xcode.app`.
4. How long the compiler takes for our longest views. SwiftUI has far more overloads than the stand-ins.
5. That `SMAppService` accepts an app signed ad hoc.
6. The order in which AppKit reports a popover's close and the click that caused it (`ReopenGuard`).
