import ForwardPortCore
import SwiftUI

struct SettingsView: View {
    let settings: SettingsWindow
    let perform: (Command) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            // On top, or a long list of hosts pushes it out of sight.
            if let problem = settings.problem { ProblemNoticeView(problem: problem) }
            login
            Divider()
            if let daemon = settings.daemon {
                if let warning = daemon.fileWarning { WarningView(text: warning) }
                scan(daemon)
                SwitchView(item: daemon.reconnect) { perform(settings.setReconnect($0)) }
                Divider()
                hidden(daemon)
            } else {
                Text(SettingsWindow.noDaemon).foregroundStyle(.secondary)
            }
        }
    }

    private var login: some View {
        VStack(alignment: .leading, spacing: 8) {
            SwitchView(item: settings.login) { perform(.openAtLogin($0)) }
            if let warning = settings.loginWarning { WarningView(text: warning) }
            if let choice = settings.loginChoice {
                ChoicesView(choices: [choice], perform: perform)
            }
            if let problem = settings.loginProblem { ProblemNoticeView(problem: problem) }
        }
    }

    private func scan(_ daemon: SettingsWindow.Daemon) -> some View {
        let (settings, perform) = (settings, perform)
        return HStack(spacing: 12) {
            Text(SettingsWindow.Daemon.scanTitle).accessibilityHidden(true)
            Spacer(minLength: 0)
            Picker(
                SettingsWindow.Daemon.scanTitle,
                selection: Binding(
                    get: { daemon.scanEvery }, set: { perform(settings.setScan($0)) })
            ) {
                ForEach(daemon.scanTimes) { time in Text(time.title).tag(time.seconds) }
            }
            .pickerStyle(.menu)
            .labelsHidden()
            .fixedSize()
            .disabled(!daemon.canChangeScan)
        }
    }

    private func hidden(_ daemon: SettingsWindow.Daemon) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(SettingsWindow.Daemon.hiddenTitle)
                .fontWeight(.semibold)
                .accessibilityAddTraits(.isHeader)
            if daemon.hidden.isEmpty {
                Text(daemon.noHidden).foregroundStyle(.secondary)
            } else if daemon.isLong {
                ScrollView { rows(daemon.hidden) }.frame(height: 200)
            } else {
                rows(daemon.hidden)
            }
        }
    }

    private func rows(_ hosts: [SettingsWindow.Hidden]) -> some View {
        VStack(spacing: 6) {
            ForEach(hosts) { host in
                HStack(spacing: 12) {
                    // Cut in the middle: the end of a name is what tells two hosts apart.
                    Text(host.name)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(host.name)
                    Spacer(minLength: 0)
                    ChoicesView(choices: [host.show], perform: perform)
                }
            }
        }
    }
}

private struct SwitchView: View {
    let item: SettingsWindow.Switch
    let set: (Bool) -> Void

    var body: some View {
        let (item, set) = (item, set)
        return VStack(alignment: .leading, spacing: 2) {
            Toggle(item.title, isOn: Binding(get: { item.isOn }, set: { set($0) }))
                .disabled(!item.isEnabled)
                .accessibilityHint(item.note)
            Text(item.note)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
        }
    }
}

/// Why something did not work, in the window it was asked in.
struct ProblemNoticeView: View {
    let problem: Notice

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            WarningView(text: problem.text)
            if !problem.sshText.isEmpty { QuoteView(lines: problem.sshText) }
        }
    }
}
