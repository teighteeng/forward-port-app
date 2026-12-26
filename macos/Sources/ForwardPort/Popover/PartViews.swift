import ForwardPortCore
import SwiftUI

// The parts that several screens share. The SwiftUI calls that are new in this folder were
// looked up on 2026-12-25 at developer.apple.com/documentation/swiftui: all exist in macOS 15.
// Text fields set no style: `roundedBorder` is deprecated in macOS 27.3, and the default one
// is "the recommended style based on the current platform".

extension Binding where Value: Sendable {
    /// For a segmented picker. SwiftUI sets its choice while it updates the views (seen on macOS
    /// 27.3), and the model may not change then: "Publishing changes from within view updates".
    @MainActor var afterUpdate: Binding<Value> {
        let direct = self
        return Binding(
            get: { direct.wrappedValue },
            set: { value in Task { @MainActor in direct.wrappedValue = value } })
    }
}

/// A sign and a text, such as a tick and "Connected".
struct StatusLineView: View {
    let line: StatusLine

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            if let sign = line.sign {
                Image(systemName: sign.symbol)
                    .foregroundStyle(line.tone.color)
                    .accessibilityHidden(true)
            }
            Text(line.text).foregroundStyle(.secondary)
        }
    }
}

struct WarningSign: View {
    var body: some View {
        Image(systemName: StatusLine.Sign.warning.symbol)
            .foregroundStyle(Color.orange)
            .accessibilityHidden(true)
    }
}

/// What ssh or a server wrote, apart from our own words.
struct QuoteView: View {
    var title = Message.sshTextTitle
    let lines: [String]
    var size = Size.cut

    enum Size {
        /// The first 8 rows, and all of it when the pointer rests on it.
        case cut
        case all
        /// All of it, in a field that scrolls and starts at the end.
        case scrolls
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
            switch size {
            case .cut: text.lineLimit(8).help(lines.joined(separator: "\n"))
            case .all: text.fixedSize(horizontal: false, vertical: true)
            case .scrolls:
                ScrollView { text.frame(maxWidth: .infinity, alignment: .leading) }
                    .defaultScrollAnchor(.bottom)
                    .frame(height: 130)
            }
        }
        .multilineTextAlignment(.leading)
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 6))
    }

    private var text: some View {
        Text(lines.joined(separator: "\n"))
            .font(.subheadline.monospaced())
            .textSelection(.enabled)
    }
}

/// In place of a list.
struct MessageView: View {
    let message: Message
    let perform: (Command) -> Void

    var body: some View {
        VStack(spacing: 10) {
            Text(message.title)
                .fontWeight(.semibold)
                .accessibilityAddTraits(.isHeader)
            Text(message.text).foregroundStyle(.secondary)
            if !message.sshText.isEmpty { QuoteView(lines: message.sshText) }
            ChoicesView(choices: message.choices, perform: perform)
        }
        .multilineTextAlignment(.center)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 24)
        .padding(.vertical, 32)
        .frame(maxWidth: .infinity)
    }
}

struct BannerView: View {
    let banner: Banner
    let perform: (Command) -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            WarningSign()
            VStack(alignment: .leading, spacing: 8) {
                Text(banner.text).fixedSize(horizontal: false, vertical: true)
                if let choice = banner.choice {
                    ChoicesView(choices: [choice], perform: perform)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color.orange.opacity(0.12))
    }
}

/// What went wrong with the last click.
struct NoticeView: View {
    let notice: Notice
    let perform: (Command) -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            WarningSign()
            VStack(alignment: .leading, spacing: 8) {
                Text(notice.text).fixedSize(horizontal: false, vertical: true)
                if !notice.sshText.isEmpty { QuoteView(lines: notice.sshText) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            IconButton(symbol: "xmark", label: Notice.dismissLabel) { perform(.dismissNotice) }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color.orange.opacity(0.12))
    }
}

struct ChoicesView: View {
    let choices: [Choice]
    /// Space presses the button with the focus when keyboard navigation is on in macOS.
    var focusesDefault = false
    let perform: (Command) -> Void

    @FocusState private var focused: String?

    var body: some View {
        VStack(spacing: 6) {
            HStack(spacing: 8) {
                ForEach(choices, id: \.title) { choice in
                    Button(choice.title) { perform(choice.command) }
                        .keyboardShortcut(shortcut(choice))
                        .accessibilityLabel(choice.label)
                        .accessibilityHint(choice.why ?? "")
                        .disabled(!choice.isEnabled)
                        .focused($focused, equals: choice.title)
                }
            }
            if let why = choices.compactMap(\.why).first {
                Text(why)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .onAppear {
            if focusesDefault { focused = choices.first(where: \.isDefault)?.title }
        }
    }

    private func shortcut(_ choice: Choice) -> KeyboardShortcut? {
        if choice.isDefault { return .defaultAction }
        return choice.isCancel ? .cancelAction : nil
    }
}

struct IconButton: View {
    let symbol: String
    let label: String
    let action: () -> Void

    var body: some View {
        Button(action: action) { Image(systemName: symbol) }
            .buttonStyle(.borderless)
            .help(label)
            .accessibilityLabel(label)
    }
}

/// A menu behind a sign. It has a border next to a button, as the second half of it.
struct IconMenu: View {
    let symbol: String
    let label: String
    let entries: [MenuEntry]
    let perform: (Command) -> Void

    var body: some View {
        Menu {
            // By place: an entry has no name of its own.
            ForEach(Array(entries.enumerated()), id: \.offset) { _, entry in
                MenuEntryView(entry: entry, perform: perform)
            }
        } label: {
            Image(systemName: symbol)
        }
        .menuStyle(.button)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(label)
        .accessibilityLabel(label)
    }
}

private struct MenuEntryView: View {
    let entry: MenuEntry
    let perform: (Command) -> Void

    var body: some View {
        switch entry {
        case .divider:
            Divider()
        case .unavailable(let title, let why):
            Button(title) {}.disabled(true)
            // A menu shows plain text as a line that cannot be picked.
            Text(why)
        case .item(let title, let command, nil):
            Button(title) { perform(command) }
        case .item(let title, let command, let isOn?):
            // In a menu a toggle is an entry with a tick. The daemon's next state moves it.
            Toggle(title, isOn: Binding(get: { isOn }, set: { _ in perform(command) }))
        }
    }
}

/// The usual action, and an arrow with the others.
struct SplitButton: View {
    let main: Choice?
    let menuLabel: String
    let menu: [MenuEntry]
    let perform: (Command) -> Void

    var body: some View {
        HStack(spacing: 2) {
            if let main {
                Button(main.title) { perform(main.command) }
                    .accessibilityLabel(main.label)
            }
            if !menu.isEmpty {
                IconMenu(
                    symbol: "chevron.down", label: menuLabel, entries: menu, perform: perform)
            }
        }
        .controlSize(.small)
        .fixedSize()
    }
}

/// A whole row that leads to another screen.
struct RowButton<Content: View>: View {
    let action: () -> Void
    @ViewBuilder let content: Content
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                content
                Image(systemName: "chevron.right")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, 10)
            .background(
                isHovered ? Color.primary.opacity(0.08) : Color.clear,
                in: RoundedRectangle(cornerRadius: 6)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
        .padding(.horizontal, 6)
    }
}

struct SectionTitle: View {
    let title: String

    var body: some View {
        Text(title)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.secondary)
            .accessibilityAddTraits(.isHeader)
            .padding(.horizontal, 16)
            .padding(.top, 10)
            .padding(.bottom, 4)
    }
}

extension StatusLine.Sign {
    fileprivate var symbol: String {
        switch self {
        case .check: "checkmark.circle"
        case .warning: "exclamationmark.triangle"
        case .cross: "xmark.circle"
        case .waiting: "arrow.triangle.2.circlepath"
        case .off: "minus.circle"
        case .key: "key"
        }
    }
}

extension StatusLine.Tone {
    fileprivate var color: Color {
        switch self {
        case .good: .green
        case .warning: .orange
        case .bad: .red
        case .quiet: .secondary
        }
    }
}
