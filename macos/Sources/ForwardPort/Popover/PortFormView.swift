import ForwardPortCore
import SwiftUI

/// A question below a port or a tunnel.
struct PortFormView: View {
    @ObservedObject var model: AppModel
    let form: PortForm
    @FocusState private var isFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                if form.isWarning { WarningSign() }
                Text(form.text).fixedSize(horizontal: false, vertical: true)
            }
            if let field = form.field {
                PortField(label: field.label, text: $model.popover.page.typed)
                    .focused($isFocused)
                ProblemView(problem: model.popover.page.formProblem)
            }
            buttons
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            form.isWarning ? Color.orange.opacity(0.12) : Color.primary.opacity(0.06),
            in: RoundedRectangle(cornerRadius: 6)
        )
        .onAppear { isFocused = true }
    }

    /// The one that Return presses is on the right.
    private var buttons: some View {
        HStack(spacing: 8) {
            Spacer(minLength: 0)
            if form.confirmIsDefault {
                cancel.keyboardShortcut(.cancelAction)
                confirm.keyboardShortcut(.defaultAction)
            } else {
                confirm
                cancel.keyboardShortcut(.defaultAction)
            }
        }
    }

    private var cancel: some View {
        Button(PortForm.cancel) { model.popover.cancelForm() }
    }

    private var confirm: some View {
        Button(form.confirm) { model.confirmForm() }
    }
}

struct PortField: View {
    let label: String
    @Binding var text: String

    var body: some View {
        HStack(spacing: 8) {
            Text(label).accessibilityHidden(true)
            TextField("", text: $text)
                .monospacedDigit()
                .frame(width: 80)
                .accessibilityLabel(label)
        }
    }
}

struct ProblemView: View {
    let problem: String?

    var body: some View {
        if let problem {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                WarningSign()
                Text(problem)
            }
            .font(.subheadline)
        }
    }
}
