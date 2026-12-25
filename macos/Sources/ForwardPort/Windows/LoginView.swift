import ForwardPortCore
import SwiftUI

/// One question of a login. `WindowView` makes a new view for each question.
struct LoginView: View {
    let login: LoginWindow
    let perform: (Command) -> Void
    /// False when it was not sent, so the text stays.
    let send: (Secret) -> Bool

    /// What the user types is only here, never in the model, which is published and compared.
    @State private var typed = ""
    @FocusState private var isFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            WindowHeading(title: login.title, isWarning: login.isFailed)
            Text(login.text)
            if let touch = login.touch { WarningView(text: touch) }
            if let quote = login.quote {
                QuoteView(
                    title: quote.title, lines: quote.lines, size: quote.isLong ? .scrolls : .all)
            }
            if let fingerprint = login.fingerprint { FactView(fact: fingerprint) }
            if let label = login.field { field(label) }
            if let warning = login.warning { WarningView(text: warning) }
            if let note = login.note {
                Text(note).font(.subheadline).foregroundStyle(.secondary)
            }
            buttons
        }
    }

    private func field(_ label: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label).accessibilityHidden(true)
            // Hidden also for a code: only the server knows what it asks for.
            SecureField("", text: $typed)
                .focused($isFocused)
                .disabled(login.isWaiting)
                .accessibilityLabel(label)
                .accessibilityHint(login.problem ?? "")
            ProblemView(problem: login.problem)
        }
        .onAppear { isFocused = true }
    }

    private var buttons: some View {
        HStack(spacing: 8) {
            if login.isWaiting { BusyView(text: LoginWindow.waiting) }
            Spacer(minLength: 0)
            // Cancel on a new host key, never Trust, which comes before it.
            ChoicesView(
                choices: login.choices, focusesDefault: login.field == nil, perform: perform)
            if let title = login.send {
                Button(title) { sendTyped() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!login.canSend(isEmpty: typed.isEmpty))
            }
        }
    }

    private func sendTyped() {
        if send(Secret(typed)) { typed = "" }
    }
}
