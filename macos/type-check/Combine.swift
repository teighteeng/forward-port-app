// Stand-in for Apple's Combine, see run.sh. Only what the app uses.

public protocol ObservableObject: AnyObject {}

@propertyWrapper
public struct Published<Value> {
    private var stored: Value
    public init(wrappedValue: Value) { stored = wrappedValue }
    public init(initialValue: Value) { stored = initialValue }

    @available(*, unavailable, message: "@Published is only available on properties of classes")
    public var wrappedValue: Value {
        get { fatalError() }
        set { fatalError() }
    }

    public struct Publisher {}
    public var projectedValue: Publisher {
        get { fatalError() }
        set { fatalError() }
    }

    public static subscript<Owner: AnyObject>(
        _enclosingInstance owner: Owner,
        wrapped wrapped: ReferenceWritableKeyPath<Owner, Value>,
        storage storage: ReferenceWritableKeyPath<Owner, Published<Value>>
    ) -> Value {
        get { owner[keyPath: storage].stored }
        set { owner[keyPath: storage].stored = newValue }
    }
}
