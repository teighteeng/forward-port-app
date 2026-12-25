import ForwardPortCore
import SwiftUI

/// The Tunnels screen.
struct TunnelListView: View {
    @ObservedObject var model: AppModel
    let list: TunnelList

    var body: some View {
        VStack(spacing: 0) {
            heading
            Divider()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let hint = list.loginHint {
                        BannerView(banner: hint, perform: model.perform)
                        Divider()
                    }
                    if let message = list.message {
                        MessageView(message: message, perform: model.perform)
                    } else {
                        TunnelTitles()
                        sections
                    }
                }
                .padding(.bottom, 6)
            }
        }
    }

    private var heading: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                IconButton(symbol: "chevron.left", label: HostDetail.backLabel) {
                    model.perform(.showHosts)
                }
                Text(TunnelList.title)
                    .fontWeight(.semibold)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                scope
            }
            TextField(TunnelList.filterHint, text: $model.popover.tunnelFilter)
                .accessibilityLabel(TunnelList.filterHint)
        }
        .padding(12)
    }

    private var scope: some View {
        // Apple's `Binding` takes closures that belong to no actor, and those cannot call the
        // model's own method.
        let perform: (Command) -> Void = model.perform
        return Picker(
            TunnelList.scopeLabel,
            selection: Binding(
                get: { list.scope.host }, set: { perform(.showTunnels($0)) })
        ) {
            ForEach(list.scopes) { scope in
                Text(scope.title).tag(scope.host)
            }
        }
        .pickerStyle(.menu)
        .labelsHidden()
        .frame(maxWidth: 230, alignment: .trailing)
    }

    private var sections: some View {
        ForEach(list.sections) { section in
            SectionTitle(title: section.title)
            ForEach(section.rows) { row in
                TunnelRowView(model: model, row: row, showsHost: true)
            }
        }
    }
}

/// "This Mac" and "Server", above the two sides of the rows.
struct TunnelTitles: View {
    var body: some View {
        HStack(spacing: TunnelRowView.spacing) {
            ForEach(HostDetail.Tunnels.titles, id: \.self) { title in
                Text(title).frame(width: TunnelRowView.side, alignment: .leading)
                if title == HostDetail.Tunnels.titles.first {
                    Color.clear.frame(width: TunnelRowView.arrow, height: 1)
                }
            }
        }
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(.secondary)
        .padding(.horizontal, 16)
        .padding(.top, 10)
        .padding(.bottom, 4)
    }
}

struct TunnelRowView: View {
    static let side: CGFloat = 110
    static let arrow: CGFloat = 14
    static let spacing: CGFloat = 6

    @ObservedObject var model: AppModel
    let row: TunnelRow
    let showsHost: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if showsHost { caption }
            line
            if let notice = row.notice {
                Text(notice).fixedSize(horizontal: false, vertical: true)
            }
            if !row.sshText.isEmpty { QuoteView(lines: row.sshText) }
            if let form = row.form {
                PortFormView(model: model, form: form)
            } else if !row.noticeChoices.isEmpty {
                ChoicesView(choices: row.noticeChoices, perform: model.perform)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
    }

    private var caption: some View {
        HStack(spacing: 12) {
            Text(row.hostName)
                .lineLimit(1)
                .truncationMode(.middle)
                .help(row.hostName)
            Spacer(minLength: 0)
            Text(row.flags).fixedSize()
        }
        .font(.subheadline)
        .foregroundStyle(.secondary)
    }

    private var line: some View {
        HStack(spacing: Self.spacing) {
            TunnelSideView(side: row.thisMac)
                .frame(width: Self.side, alignment: .leading)
            Image(systemName: row.pointsToServer ? "arrow.right" : "arrow.left")
                .foregroundStyle(.secondary)
                .frame(width: Self.arrow)
                .accessibilityLabel(row.arrowLabel)
            TunnelSideView(side: row.server)
                .frame(maxWidth: .infinity, alignment: .leading)
            IconButton(
                symbol: row.isSaved ? "bookmark.fill" : "bookmark", label: row.save.label
            ) {
                model.perform(row.save.command)
            }
            SplitButton(
                main: row.main, menuLabel: row.menuLabel, menu: row.menu, perform: model.perform)
        }
    }
}

private struct TunnelSideView: View {
    let side: TunnelRow.Side

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(side.address)
                .fontWeight(.medium)
                .monospacedDigit()
                .lineLimit(1)
            // The name of a program may be cut, a status such as "Open to anyone" never.
            StatusLineView(line: side.line)
                .font(.subheadline)
                .lineLimit(side.line.sign == nil ? 1 : nil)
                .help(side.line.text)
        }
        .accessibilityElement(children: .combine)
    }
}
