import ForwardPortCore
import SwiftUI

struct HostListView: View {
    let list: HostList
    @Binding var filter: String
    let perform: (Command) -> Void

    var body: some View {
        VStack(spacing: 0) {
            TextField(HostList.filterHint, text: $filter)
                .accessibilityLabel(HostList.filterHint)
                .padding(12)
            Divider()
            // The banners scroll too, so that several of them never push the list out.
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    banners
                    tunnels
                    if let message = list.message {
                        MessageView(message: message, perform: perform)
                    } else {
                        sections
                    }
                }
                .padding(.bottom, 6)
            }
        }
    }

    private var banners: some View {
        // By place: two banners may say the same.
        ForEach(Array(list.banners.enumerated()), id: \.offset) { _, banner in
            BannerView(banner: banner, perform: perform)
            Divider()
        }
    }

    @ViewBuilder
    private var tunnels: some View {
        if let line = list.tunnels {
            RowButton {
                perform(.showTunnels(nil))
            } content: {
                Text(TunnelList.title).fontWeight(.medium)
                Spacer(minLength: 0)
                StatusLineView(line: line)
                    .font(.subheadline)
                    .padding(.vertical, 10)
            }
            .padding(.top, 6)
        }
    }

    private var sections: some View {
        ForEach(list.sections) { section in
            SectionTitle(title: section.title)
            ForEach(section.rows) { row in
                RowButton {
                    perform(.showHost(row.id))
                } content: {
                    HostRowView(row: row)
                }
            }
        }
    }
}

private struct HostRowView: View {
    let row: HostList.Row

    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 1) {
                // Cut in the middle: the end of a name is what tells two hosts apart.
                Text(row.name)
                    .fontWeight(.medium)
                    .truncationMode(.middle)
                    .help(row.name)
                detail
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            StatusLineView(line: row.status)
                .font(.subheadline)
                .fixedSize()
        }
        .frame(height: 42)
    }

    private var detail: some View {
        HStack(spacing: 4) {
            if let mark = row.mark {
                WarningSign()
                // The first to get room: it may say that a port is open to anyone.
                Text(mark).layoutPriority(1)
            }
            Text(row.detail)
                .foregroundStyle(.secondary)
                .help(row.detail)
        }
        .font(.subheadline)
    }
}
