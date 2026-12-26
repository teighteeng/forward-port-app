// Stand-in for Apple's SwiftUI, see run.sh. Only what the app uses, with the signatures from
// developer.apple.com/documentation/swiftui, looked up on 2026-12-25. `ContentBuilder` there is
// another name for `ViewBuilder`.

@_exported import Combine
@_exported import Foundation
import AppKit

@MainActor @preconcurrency public protocol View {
    associatedtype Body: View
    @ViewBuilder @MainActor @preconcurrency var body: Self.Body { get }
}

extension Never: View {
    public var body: Never { fatalError() }
}

public protocol Leaf: View where Body == Never {}
extension Leaf {
    public var body: Never { fatalError() }
}

@resultBuilder public struct ViewBuilder {
    public static func buildExpression<Content: View>(_ content: Content) -> Content { content }
    public static func buildBlock() -> EmptyView { EmptyView() }
    public static func buildBlock<Content: View>(_ content: Content) -> Content { content }
    public static func buildBlock<each Content: View>(
        _ content: repeat each Content
    ) -> TupleView<(repeat each Content)> { TupleView() }
    public static func buildIf<Content: View>(_ content: Content?) -> Content? { content }
    public static func buildEither<A: View, B: View>(first: A) -> Either<A, B> { Either() }
    public static func buildEither<A: View, B: View>(second: B) -> Either<A, B> { Either() }
}

public struct EmptyView: Leaf { public nonisolated init() {} }
public struct TupleView<T>: Leaf { nonisolated init() {} }
public struct Either<A, B>: Leaf { nonisolated init() {} }
extension Optional: View where Wrapped: View {
    public var body: Never { fatalError() }
}
public struct Changed: Leaf { nonisolated init() {} }

// MARK: the app

@MainActor @preconcurrency public protocol App {
    associatedtype Body: Scene
    @SceneBuilder @MainActor @preconcurrency var body: Self.Body { get }
    @MainActor @preconcurrency init()
}
extension App {
    @MainActor @preconcurrency public static func main() {}
}
@MainActor @preconcurrency public protocol Scene {}
@resultBuilder public struct SceneBuilder {
    public static func buildBlock<Content: Scene>(_ content: Content) -> Content { content }
}
public struct Settings<Content: View>: Scene {
    public nonisolated init(@ViewBuilder content: () -> Content) {}
}
struct ChangedScene: Scene { nonisolated init() {} }
extension Scene {
    public nonisolated func commands<Content: Commands>(
        @CommandsBuilder content: () -> Content
    ) -> some Scene { ChangedScene() }
}
@MainActor @preconcurrency public protocol Commands {}
public struct TupleCommands<T>: Commands { nonisolated init() {} }
@resultBuilder public struct CommandsBuilder {
    public static func buildExpression<Content: Commands>(_ content: Content) -> Content { content }
    public static func buildBlock<each Content: Commands>(
        _ content: repeat each Content
    ) -> TupleCommands<(repeat each Content)> { TupleCommands() }
}
public struct CommandGroupPlacement: Sendable {
    public static let appSettings = CommandGroupPlacement()
    public static let appTermination = CommandGroupPlacement()
    public static let newItem = CommandGroupPlacement()
}
public struct CommandGroup<Content: View>: Commands {
    public nonisolated init(
        replacing group: CommandGroupPlacement, @ViewBuilder addition: () -> Content
    ) {}
}
@MainActor @preconcurrency @propertyWrapper
public struct NSApplicationDelegateAdaptor<DelegateType: NSObject & NSApplicationDelegate> {
    public init(_ delegateType: DelegateType.Type = DelegateType.self) {}
    public var wrappedValue: DelegateType { fatalError() }
}

// MARK: state

@frozen @propertyWrapper @dynamicMemberLookup public struct Binding<Value> {
    @preconcurrency
    public init(
        get: @escaping @isolated(any) @Sendable () -> Value,
        set: @escaping @isolated(any) @Sendable (Value) -> Void
    ) {}
    public var wrappedValue: Value {
        get { fatalError() }
        nonmutating set {}
    }
    public var projectedValue: Binding<Value> { self }
    public subscript<Subject>(
        dynamicMember keyPath: WritableKeyPath<Value, Subject>
    ) -> Binding<Subject> { fatalError() }
}

/// Up to Xcode 26. From Xcode 27 on `@State` is a macro, which cannot be checked here.
@frozen @propertyWrapper public struct State<Value> {
    public init(wrappedValue value: Value) {}
    public var wrappedValue: Value {
        get { fatalError() }
        nonmutating set {}
    }
    public var projectedValue: Binding<Value> { fatalError() }
}

@frozen @propertyWrapper public struct FocusState<Value: Hashable> {
    @frozen @propertyWrapper public struct Binding {
        public init() {}
        public var wrappedValue: Value {
            get { fatalError() }
            nonmutating set {}
        }
        public var projectedValue: Binding { self }
    }
    public init() where Value == Bool {}
    public init<T: Hashable>() where Value == T? {}
    public var wrappedValue: Value {
        get { fatalError() }
        nonmutating set {}
    }
    public var projectedValue: FocusState<Value>.Binding { fatalError() }
}

@MainActor @preconcurrency @propertyWrapper @frozen
public struct ObservedObject<ObjectType: ObservableObject> {
    @MainActor @preconcurrency @dynamicMemberLookup @frozen public struct Wrapper {
        public subscript<Subject>(
            dynamicMember keyPath: ReferenceWritableKeyPath<ObjectType, Subject>
        ) -> SwiftUI.Binding<Subject> { fatalError() }
    }
    public init(wrappedValue: ObjectType) { self.wrappedValue = wrappedValue }
    public var wrappedValue: ObjectType
    public var projectedValue: Wrapper { fatalError() }
}

// MARK: values

public struct LocalizedStringKey: ExpressibleByStringInterpolation {
    public init(stringLiteral value: String) {}
}
public enum HorizontalAlignment { case leading, center, trailing }
public enum VerticalAlignment { case top, center, bottom, firstTextBaseline, lastTextBaseline }
public enum Alignment { case center, leading, trailing, top, bottom, topLeading }
public enum TextAlignment { case leading, center, trailing }
public enum Visibility { case automatic, visible, hidden }
public enum ControlSize { case mini, small, regular, large }
public struct UnitPoint: Sendable {
    public static let top = UnitPoint(), bottom = UnitPoint()
}
public enum Axis {
    public struct Set: OptionSet, Sendable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let vertical = Set(rawValue: 1), horizontal = Set(rawValue: 2)
    }
}
public enum Edge {
    public struct Set: OptionSet, Sendable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let top = Set(rawValue: 1), leading = Set(rawValue: 2)
        public static let bottom = Set(rawValue: 4), trailing = Set(rawValue: 8)
        public static let all = Set(rawValue: 15)
        public static let horizontal = Set(rawValue: 10), vertical = Set(rawValue: 5)
    }
}
public struct Font: Sendable {
    public enum Weight: Sendable { case regular, medium, semibold, bold }
    public enum Design: Sendable { case `default`, monospaced }
    public enum TextStyle: Sendable { case body, caption, subheadline, headline }
    public static let body = Font(), caption = Font(), subheadline = Font(), headline = Font()
    public func weight(_ weight: Weight) -> Font { self }
    public func monospaced() -> Font { self }
    @available(*, deprecated, message: "deprecated in macOS 27.3")
    public static func system(_ style: TextStyle, design: Design = .default) -> Font { Font() }
}

public protocol ShapeStyle {}
public struct Color: Leaf, ShapeStyle, Sendable {
    public static let red = Color(), orange = Color(), yellow = Color(), green = Color()
    public static let primary = Color(), secondary = Color(), clear = Color()
    public func opacity(_ opacity: Double) -> Color { self }
}
extension ShapeStyle where Self == Color {
    public static var red: Color { Color() }
    public static var orange: Color { Color() }
    public static var green: Color { Color() }
}
public struct HierarchicalShapeStyle: ShapeStyle {}
extension ShapeStyle where Self == HierarchicalShapeStyle {
    public static var primary: HierarchicalShapeStyle { .init() }
    public static var secondary: HierarchicalShapeStyle { .init() }
}
public protocol Shape: View {}
public protocol InsettableShape: Shape {}
public struct Rectangle: Leaf, InsettableShape { public nonisolated init() {} }
public enum RoundedCornerStyle { case circular, continuous }
public struct RoundedRectangle: Leaf, InsettableShape {
    public nonisolated init(cornerRadius: CGFloat, style: RoundedCornerStyle = .continuous) {}
}

public struct KeyEquivalent: Sendable, ExpressibleByExtendedGraphemeClusterLiteral {
    public init(extendedGraphemeClusterLiteral: Character) {}
}
public struct EventModifiers: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let command = EventModifiers(rawValue: 1)
}
public struct KeyboardShortcut: Sendable {
    public static let defaultAction = KeyboardShortcut()
    public static let cancelAction = KeyboardShortcut()
}
public struct AccessibilityTraits: Sendable {
    public static let isHeader = AccessibilityTraits()
}
public struct AccessibilityChildBehavior: Sendable {
    public static let ignore = AccessibilityChildBehavior()
    public static let combine = AccessibilityChildBehavior()
}

// MARK: views

public struct Text: Leaf {
    public enum TruncationMode { case head, tail, middle }
    @_disfavoredOverload public nonisolated init<S: StringProtocol>(_ content: S) {}
    public nonisolated init(_ key: LocalizedStringKey) {}
    public nonisolated func font(_ font: Font?) -> Text { self }
    public nonisolated func fontWeight(_ weight: Font.Weight?) -> Text { self }
    public nonisolated func monospacedDigit() -> Text { self }
}
public struct Image: Leaf { public nonisolated init(systemName: String) {} }
public struct Divider: Leaf { public nonisolated init() {} }
public struct Spacer: Leaf { public nonisolated init(minLength: CGFloat? = nil) {} }

public struct HStack<Content: View>: Leaf {
    public nonisolated init(
        alignment: VerticalAlignment = .center, spacing: CGFloat? = nil,
        @ViewBuilder content: () -> Content
    ) {}
}
public struct VStack<Content: View>: Leaf {
    public nonisolated init(
        alignment: HorizontalAlignment = .center, spacing: CGFloat? = nil,
        @ViewBuilder content: () -> Content
    ) {}
}
public struct LazyVStack<Content: View>: Leaf {
    public nonisolated init(
        alignment: HorizontalAlignment = .center, spacing: CGFloat? = nil,
        @ViewBuilder content: () -> Content
    ) {}
}
public struct ScrollView<Content: View>: Leaf {
    public nonisolated init(_ axes: Axis.Set = .vertical, @ViewBuilder content: () -> Content) {}
}
public struct ForEach<Data: RandomAccessCollection, ID: Hashable, Content: View>: Leaf {
    public nonisolated init(
        _ data: Data, @ViewBuilder content: @escaping (Data.Element) -> Content
    ) where ID == Data.Element.ID, Data.Element: Identifiable {}
    public nonisolated init(
        _ data: Data, id: KeyPath<Data.Element, ID>,
        @ViewBuilder content: @escaping (Data.Element) -> Content
    ) {}
}
public struct Button<Label: View>: Leaf {
    @preconcurrency public nonisolated init(
        action: @escaping @MainActor () -> Void, @ViewBuilder label: () -> Label
    ) {}
}
extension Button where Label == Text {
    @preconcurrency public nonisolated init(
        _ titleKey: LocalizedStringKey, action: @escaping @MainActor () -> Void
    ) {}
    @_disfavoredOverload @preconcurrency public nonisolated init<S: StringProtocol>(
        _ title: S, action: @escaping @MainActor () -> Void
    ) {}
}
public struct Menu<Label: View, Content: View>: Leaf {
    public nonisolated init(
        @ViewBuilder content: () -> Content, @ViewBuilder label: () -> Label
    ) {}
}
extension Menu where Label == Text {
    public nonisolated init(_ key: LocalizedStringKey, @ViewBuilder content: () -> Content) {}
    @_disfavoredOverload public nonisolated init<S: StringProtocol>(
        _ title: S, @ViewBuilder content: () -> Content
    ) {}
}
public struct Picker<Label: View, Selection: Hashable, Content: View>: Leaf {}
extension Picker where Label == Text {
    public nonisolated init(
        _ key: LocalizedStringKey, selection: Binding<Selection>,
        @ViewBuilder content: () -> Content
    ) {}
    @_disfavoredOverload public nonisolated init<S: StringProtocol>(
        _ title: S, selection: Binding<Selection>, @ViewBuilder content: () -> Content
    ) {}
}
public struct Toggle<Label: View>: Leaf {}
extension Toggle where Label == Text {
    @_disfavoredOverload
    public nonisolated init<S: StringProtocol>(_ title: S, isOn: Binding<Bool>) {}
}
public struct TextField<Label: View>: Leaf {}
extension TextField where Label == Text {
    public nonisolated init(_ key: LocalizedStringKey, text: Binding<String>) {}
    @_disfavoredOverload
    public nonisolated init<S: StringProtocol>(_ title: S, text: Binding<String>) {}
}
public struct SecureField<Label: View>: Leaf {}
extension SecureField where Label == Text {
    public nonisolated init(_ key: LocalizedStringKey, text: Binding<String>) {}
    @_disfavoredOverload
    public nonisolated init<S: StringProtocol>(_ title: S, text: Binding<String>) {}
}
public struct ProgressView<Label: View, CurrentValueLabel: View>: Leaf {}
extension ProgressView where CurrentValueLabel == EmptyView {
    public nonisolated init() where Label == EmptyView {}
}

public protocol TimelineSchedule {}
public struct PeriodicTimelineSchedule: TimelineSchedule {}
extension TimelineSchedule where Self == PeriodicTimelineSchedule {
    public static func periodic(
        from startDate: Date, by interval: TimeInterval
    ) -> PeriodicTimelineSchedule { .init() }
}
public struct TimelineViewDefaultContext { public var date: Date }
public struct TimelineView<Schedule: TimelineSchedule, Content: View>: Leaf {
    public nonisolated init(
        _ schedule: Schedule,
        @ViewBuilder content: @escaping (TimelineViewDefaultContext) -> Content
    ) {}
}

// MARK: modifiers

public protocol TextSelectability {}
public struct EnabledTextSelectability: TextSelectability {}
extension TextSelectability where Self == EnabledTextSelectability {
    public static var enabled: EnabledTextSelectability { .init() }
}
public protocol ButtonStyle {}
public protocol PrimitiveButtonStyle {}
public struct PlainButtonStyle: PrimitiveButtonStyle {}
public struct LinkButtonStyle: PrimitiveButtonStyle {}
public struct BorderlessButtonStyle: PrimitiveButtonStyle {}
extension PrimitiveButtonStyle where Self == PlainButtonStyle {
    public static var plain: Self { .init() }
}
extension PrimitiveButtonStyle where Self == LinkButtonStyle {
    public static var link: Self { .init() }
}
extension PrimitiveButtonStyle where Self == BorderlessButtonStyle {
    public static var borderless: Self { .init() }
}
public protocol MenuStyle {}
public struct ButtonMenuStyle: MenuStyle {}
extension MenuStyle where Self == ButtonMenuStyle { public static var button: Self { .init() } }
public protocol PickerStyle {}
public struct SegmentedPickerStyle: PickerStyle {}
public struct MenuPickerStyle: PickerStyle {}
extension PickerStyle where Self == SegmentedPickerStyle {
    public static var segmented: Self { .init() }
}
extension PickerStyle where Self == MenuPickerStyle { public static var menu: Self { .init() } }

extension View {
    public nonisolated func frame(
        width: CGFloat? = nil, height: CGFloat? = nil, alignment: Alignment = .center
    ) -> some View { Changed() }
    public nonisolated func frame(
        minWidth: CGFloat? = nil, idealWidth: CGFloat? = nil, maxWidth: CGFloat? = nil,
        minHeight: CGFloat? = nil, idealHeight: CGFloat? = nil, maxHeight: CGFloat? = nil,
        alignment: Alignment = .center
    ) -> some View { Changed() }
    public nonisolated func padding(
        _ edges: Edge.Set = .all, _ length: CGFloat? = nil
    ) -> some View { Changed() }
    public nonisolated func padding(_ length: CGFloat) -> some View { Changed() }
    public nonisolated func background<S: ShapeStyle>(
        _ style: S, ignoresSafeAreaEdges edges: Edge.Set = .all
    ) -> some View { Changed() }
    public nonisolated func background<S: ShapeStyle, T: InsettableShape>(
        _ style: S, in shape: T
    ) -> some View { Changed() }
    public nonisolated func foregroundStyle<S: ShapeStyle>(_ style: S) -> some View { Changed() }
    public nonisolated func fixedSize() -> some View { Changed() }
    public nonisolated func fixedSize(horizontal: Bool, vertical: Bool) -> some View { Changed() }
    public nonisolated func font(_ font: Font?) -> some View { Changed() }
    public nonisolated func fontWeight(_ weight: Font.Weight?) -> some View { Changed() }
    public nonisolated func monospacedDigit() -> some View { Changed() }
    public nonisolated func lineLimit(_ number: Int?) -> some View { Changed() }
    public nonisolated func truncationMode(_ mode: Text.TruncationMode) -> some View { Changed() }
    public nonisolated func multilineTextAlignment(
        _ alignment: TextAlignment
    ) -> some View { Changed() }
    public nonisolated func textSelection<S: TextSelectability>(
        _ selectability: S
    ) -> some View { Changed() }
    @_disfavoredOverload
    public nonisolated func help<S: StringProtocol>(_ text: S) -> some View { Changed() }
    public nonisolated func help(_ key: LocalizedStringKey) -> some View { Changed() }
    @_disfavoredOverload public nonisolated func accessibilityLabel<S: StringProtocol>(
        _ label: S
    ) -> some View { Changed() }
    public nonisolated func accessibilityLabel(_ key: LocalizedStringKey) -> some View { Changed() }
    @_disfavoredOverload public nonisolated func accessibilityHint<S: StringProtocol>(
        _ hint: S
    ) -> some View { Changed() }
    public nonisolated func accessibilityHidden(_ hidden: Bool) -> some View { Changed() }
    public nonisolated func accessibilityAddTraits(
        _ traits: AccessibilityTraits
    ) -> some View { Changed() }
    public nonisolated func accessibilityElement(
        children: AccessibilityChildBehavior = .ignore
    ) -> some View { Changed() }
    public nonisolated func keyboardShortcut(
        _ key: KeyEquivalent, modifiers: EventModifiers = .command
    ) -> some View { Changed() }
    public nonisolated func keyboardShortcut(
        _ shortcut: KeyboardShortcut
    ) -> some View { Changed() }
    public nonisolated func keyboardShortcut(
        _ shortcut: KeyboardShortcut?
    ) -> some View { Changed() }
    public nonisolated func buttonStyle<S: ButtonStyle>(_ style: S) -> some View { Changed() }
    public nonisolated func buttonStyle<S: PrimitiveButtonStyle>(
        _ style: S
    ) -> some View { Changed() }
    public nonisolated func menuStyle<S: MenuStyle>(_ style: S) -> some View { Changed() }
    public nonisolated func menuIndicator(_ visibility: Visibility) -> some View { Changed() }
    public nonisolated func pickerStyle<S: PickerStyle>(_ style: S) -> some View { Changed() }
    public nonisolated func labelsHidden() -> some View { Changed() }
    public nonisolated func controlSize(_ controlSize: ControlSize) -> some View { Changed() }
    public nonisolated func contentShape<S: Shape>(
        _ shape: S, eoFill: Bool = false
    ) -> some View { Changed() }
    public nonisolated func onHover(
        perform action: @escaping (Bool) -> Void
    ) -> some View { Changed() }
    public nonisolated func onAppear(perform action: (() -> Void)? = nil) -> some View { Changed() }
    public nonisolated func disabled(_ disabled: Bool) -> some View { Changed() }
    public nonisolated func focused(
        _ condition: FocusState<Bool>.Binding
    ) -> some View { Changed() }
    public nonisolated func focused<Value: Hashable>(
        _ binding: FocusState<Value>.Binding, equals value: Value
    ) -> some View { Changed() }
    public nonisolated func layoutPriority(_ value: Double) -> some View { Changed() }
    public nonisolated func tag<V: Hashable>(
        _ tag: V, includeOptional: Bool = true
    ) -> some View { Changed() }
    public nonisolated func id<ID: Hashable>(_ id: ID) -> some View { Changed() }
    public nonisolated func defaultScrollAnchor(_ anchor: UnitPoint?) -> some View { Changed() }
}

// MARK: AppKit

public struct NSHostingSizingOptions: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let preferredContentSize = NSHostingSizingOptions(rawValue: 8)
}
@MainActor @preconcurrency open class NSHostingController<Content: View>: NSViewController {
    public init(rootView: Content) {}
    public var sizingOptions: NSHostingSizingOptions { get { fatalError() } set {} }
}
