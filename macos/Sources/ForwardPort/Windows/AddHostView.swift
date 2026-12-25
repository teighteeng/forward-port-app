import ForwardPortCore
import SwiftUI

struct AddHostView: View {
    let window: AddHostWindow
    @Binding var input: NewHostInput
    let perform: (Command) -> Void
    @FocusState private var isFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            WindowHeading(title: AddHostWindow.title)
            Text(AddHostWindow.text)
            fields.disabled(window.isWaiting)
            if let problem = window.problem { ProblemNoticeView(problem: problem) }
            HStack(spacing: 8) {
                if window.isWaiting { BusyView(text: AddHostWindow.waiting) }
                Spacer(minLength: 0)
                ChoicesView(choices: window.choices, perform: perform)
            }
        }
        .onAppear { isFocused = true }
    }

    private var fields: some View {
        VStack(alignment: .leading, spacing: 12) {
            FieldView(AddHostWindow.name, window.problem(.name)) {
                TextField("", text: $input.name).focused($isFocused)
            }
            HStack(alignment: .top, spacing: 10) {
                FieldView(AddHostWindow.address, window.problem(.address)) {
                    TextField("", text: $input.address)
                }
                // Wide enough for the sentence below it.
                FieldView(AddHostWindow.port, window.problem(.port)) {
                    TextField("", text: $input.port).monospacedDigit()
                }
                .frame(width: 130)
            }
            FieldView(AddHostWindow.user, window.problem(.user)) {
                TextField("", text: $input.user)
            }
            FieldView(AddHostWindow.keyFile, window.problem(.keyFile)) {
                TextField(AddHostWindow.keyFileHint, text: $input.keyFile)
            } beside: {
                ChoicesView(choices: [AddHostWindow.keyFileChoice], perform: perform)
            }
            FieldView(AddHostWindow.jumpHost, window.problem(.jumpHost)) {
                Picker(AddHostWindow.jumpHost, selection: $input.jumpHost) {
                    ForEach(window.jumpHosts) { host in Text(host.title).tag(host.name) }
                }
                .pickerStyle(.menu)
                .labelsHidden()
            }
        }
    }
}

/// A field with its label above it and what is wrong with it below.
private struct FieldView<Field: View, Beside: View>: View {
    let label: String
    let problem: String?
    let field: Field
    let beside: Beside

    init(
        _ label: String, _ problem: String?, @ViewBuilder field: () -> Field,
        @ViewBuilder beside: () -> Beside = { EmptyView() }
    ) {
        self.label = label
        self.problem = problem
        self.field = field()
        self.beside = beside()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label).accessibilityHidden(true)
            HStack(spacing: 8) {
                // On the field alone: a button beside it has a label of its own.
                field
                    .accessibilityLabel(label)
                    .accessibilityHint(problem ?? "")
                beside
            }
            ProblemView(problem: problem)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
