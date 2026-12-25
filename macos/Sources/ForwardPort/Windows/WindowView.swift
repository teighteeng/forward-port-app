import ForwardPortCore
import SwiftUI

/// What is in one of the windows next to the popover.
struct WindowView: View {
    @ObservedObject var model: AppModel
    let window: AppWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            // Or somebody types a real password into a sample.
            if model.popover.sample != nil {
                Text(SampleData.banner)
                    .fontWeight(.semibold)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.yellow.opacity(0.25))
            }
            content
        }
        .padding(20)
        .frame(width: 460, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder
    private var content: some View {
        switch window {
        case .login(let id):
            if let login = model.popover.loginWindow(id) {
                LoginView(
                    login: login, perform: model.perform, send: { model.answer(id, $0) }
                )
                // Another question is another view, with an empty field. So is a failed login.
                .id(login.question)
            }
        case .keyChange:
            if let change = model.popover.keyChangeWindow {
                KeyChangeView(change: change, perform: model.perform)
            }
        case .quit:
            if let quit = model.popover.quitWindow {
                QuitView(quit: quit, perform: model.perform)
            }
        case .settings:
            if let settings = model.popover.settingsWindow {
                SettingsView(settings: settings, perform: model.perform)
            }
        case .addHost:
            if let add = model.popover.addHostWindow {
                AddHostView(
                    window: add, input: $model.popover.newHost, perform: model.perform)
            }
        }
    }
}

struct WindowHeading: View {
    let title: String
    var isWarning = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            if isWarning { WarningSign() }
            Text(title).accessibilityAddTraits(.isHeader)
        }
        .font(.headline)
    }
}

/// A sentence with a warning sign.
struct WarningView: View {
    let text: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            WarningSign()
            Text(text)
        }
    }
}

/// A fingerprint or a command, to compare or to copy.
struct FactView: View {
    let fact: Fact

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(fact.label)
                .font(.subheadline)
                .foregroundStyle(.secondary)
            Text(fact.value)
                .font(.body.monospaced())
                .textSelection(.enabled)
        }
        .accessibilityElement(children: .combine)
    }
}

struct BusyView: View {
    let text: String

    var body: some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text(text).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }
}
