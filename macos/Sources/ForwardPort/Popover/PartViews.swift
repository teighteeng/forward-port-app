import ForwardPortCore
import SwiftUI

/// A sign and a text, such as a tick and "Connected".
struct StatusLineView: View {
    let line: StatusLine

    var body: some View {
        HStack(spacing: 4) {
            if let sign = line.sign {
                Image(systemName: sign.symbol)
                    .foregroundStyle(line.tone.color)
                    .accessibilityHidden(true)
            }
            Text(line.text).foregroundStyle(.secondary)
        }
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
            if !message.sshText.isEmpty {
                VStack(alignment: .leading, spacing: 2) {
                    Text(Message.sshTextTitle)
                    Text(message.sshText.joined(separator: "\n"))
                        .font(.system(.subheadline, design: .monospaced))
                        .lineLimit(8)
                        .textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            ChoicesView(choices: message.choices, perform: perform)
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct BannerView: View {
    let banner: Banner
    let perform: (Command) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(banner.text).fixedSize(horizontal: false, vertical: true)
            if let choice = banner.choice {
                ChoicesView(choices: [choice], perform: perform)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}

struct ChoicesView: View {
    let choices: [Choice]
    let perform: (Command) -> Void

    var body: some View {
        HStack(spacing: 8) {
            // The window to add a host comes later.
            ForEach(choices.filter { $0.command != .addHost }, id: \.title) { choice in
                Button(choice.title) { perform(choice.command) }
                    .keyboardShortcut(choice.isDefault ? KeyboardShortcut.defaultAction : nil)
                    .accessibilityLabel(choice.label)
            }
        }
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
