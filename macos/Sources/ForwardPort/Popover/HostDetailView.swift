import ForwardPortCore
import SwiftUI

/// The page of one host.
struct HostDetailView: View {
    @ObservedObject var model: AppModel
    let host: HostDetail

    var body: some View {
        VStack(spacing: 0) {
            heading
            Divider()
            // All of it scrolls: three tunnels with a question each leave no room for a list.
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let touch = host.touch {
                        BannerView(banner: touch, perform: model.perform)
                        Divider()
                    }
                    if let sameName = host.sameName {
                        Text(sameName)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                        Divider()
                    }
                    if let tunnels = host.tunnels {
                        HostTunnelsView(model: model, tunnels: tunnels)
                        Divider()
                    }
                    if !host.tabs.isEmpty { tabs }
                    if let form = host.form {
                        PortFormView(model: model, form: form)
                            .padding(.horizontal, 12)
                            .padding(.bottom, 8)
                    }
                    ports
                }
                .padding(.bottom, 6)
            }
        }
    }

    private var heading: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            IconButton(symbol: "chevron.left", label: HostDetail.backLabel) {
                model.perform(.showHosts)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(host.name)
                    .fontWeight(.semibold)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                Text(host.login)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(host.login)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            StatusLineView(line: host.status)
                .font(.subheadline)
                .fixedSize()
            IconMenu(
                symbol: "ellipsis", label: HostDetail.menuLabel, entries: host.menu,
                perform: model.perform
            )
            .buttonStyle(.borderless)
        }
        .padding(12)
    }

    private var tabs: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker(HostDetail.tabsLabel, selection: $model.popover.page.side.afterUpdate) {
                ForEach(host.tabs, id: \.side) { tab in
                    Text(tab.title).tag(tab.side)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            if host.showsFilter {
                TextField(HostDetail.filterHint, text: $model.popover.page.filter)
                    .accessibilityLabel(HostDetail.filterHint)
            }
            ForEach(host.notes, id: \.self) { note in
                Text(note)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let type = host.typePort {
                Button(type.title) { model.perform(type.command) }
                    .buttonStyle(.link)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
    }

    @ViewBuilder
    private var ports: some View {
        switch host.body {
        case .message(let message):
            MessageView(message: message, perform: model.perform)
        case .byNumber(let form):
            ByNumberView(model: model, form: form)
        case .ports(let ports):
            ForEach(ports.rows) { row in
                PortRowView(model: model, row: row)
            }
            if let system = ports.system {
                LinkButton(choice: system, perform: model.perform)
            }
        }
    }
}

private struct HostTunnelsView: View {
    @ObservedObject var model: AppModel
    let tunnels: HostDetail.Tunnels

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !tunnels.rows.isEmpty { TunnelTitles() }
            ForEach(tunnels.rows) { row in
                TunnelRowView(model: model, row: row, showsHost: false)
            }
            if let empty = tunnels.empty {
                Text(empty)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 16)
                    .padding(.top, 12)
            }
            if let showAll = tunnels.showAll {
                LinkButton(choice: showAll, perform: model.perform)
            }
            if let hint = tunnels.loginHint {
                BannerView(banner: hint, perform: model.perform).padding(.top, 8)
            }
        }
        .padding(.bottom, 8)
    }
}

private struct LinkButton: View {
    let choice: Choice
    let perform: (Command) -> Void

    var body: some View {
        Button(choice.title) { perform(choice.command) }
            .buttonStyle(.link)
            .accessibilityLabel(choice.label)
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
    }
}

private struct PortRowView: View {
    @ObservedObject var model: AppModel
    let row: HostDetail.PortRow

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                port
                if row.form == nil { action }
            }
            if let form = row.form { PortFormView(model: model, form: form) }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
    }

    private var port: some View {
        HStack(spacing: 10) {
            Text(row.port)
                .fontWeight(.medium)
                .monospacedDigit()
                .frame(width: 44, alignment: .trailing)
            VStack(alignment: .leading, spacing: 0) {
                Text(row.program)
                    .foregroundStyle(row.programIsKnown ? Color.primary : Color.secondary)
                    .help(row.program)
                    .lineLimit(1)
                Text(row.detail)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .help(row.detailHelp)
                    // The note is a sentence: cut off, it says nothing.
                    .lineLimit(row.isNotReached ? 2 : 1)
                    .fixedSize(horizontal: false, vertical: row.isNotReached)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var action: some View {
        if let tunnel = row.tunnel {
            StatusLineView(line: tunnel)
                .font(.subheadline)
                .fixedSize()
        } else if !row.isNotReached {
            SplitButton(
                main: row.main, menuLabel: row.menuLabel, menu: row.menu, perform: model.perform)
        }
    }
}

/// The user types the port, because the server or this Mac cannot be scanned.
private struct ByNumberView: View {
    @ObservedObject var model: AppModel
    let form: ByNumber

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(form.title)
                .fontWeight(.semibold)
                .accessibilityAddTraits(.isHeader)
            Text(form.text).foregroundStyle(.secondary)
            if !form.sshText.isEmpty { QuoteView(lines: form.sshText) }
            VStack(alignment: .trailing, spacing: 8) {
                if form.isExpose {
                    PortField(
                        label: ByNumber.localPort, text: $model.popover.page.exposeLocalPort)
                    PortField(
                        label: ByNumber.serverPort, text: $model.popover.page.exposeServerPort)
                } else {
                    PortField(label: ByNumber.serverPort, text: $model.popover.page.serverPort)
                    PortField(label: ByNumber.localPort, text: $model.popover.page.localPort)
                }
                ProblemView(problem: model.popover.page.numberProblem)
                HStack(spacing: 8) {
                    ChoicesView(choices: form.others, perform: model.perform)
                    Button(form.confirm) { model.forwardByNumber() }
                        .keyboardShortcut(
                            form.forwardIsDefault ? KeyboardShortcut.defaultAction : nil)
                }
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
    }
}
