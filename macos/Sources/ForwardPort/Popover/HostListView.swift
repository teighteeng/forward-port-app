import ForwardPortCore
import SwiftUI

struct HostListView: View {
    let list: HostList
    let perform: (Command) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // By place: two banners may say the same.
            ForEach(Array(list.banners.enumerated()), id: \.offset) { _, banner in
                BannerView(banner: banner, perform: perform)
                Divider()
            }
            if let tunnels = list.tunnels {
                HStack(spacing: 10) {
                    Text("Tunnels").fontWeight(.medium)
                    Spacer(minLength: 0)
                    StatusLineView(line: tunnels).font(.subheadline)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .accessibilityElement(children: .combine)
                Divider()
            }
            if let message = list.message {
                MessageView(message: message, perform: perform)
            } else {
                sections
            }
        }
    }

    private var sections: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(list.sections) { section in
                    Text(section.title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .accessibilityAddTraits(.isHeader)
                        .padding(.top, 10)
                        .padding(.bottom, 4)
                    ForEach(section.rows) { row in
                        HostRowView(row: row)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.bottom, 6)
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
                HStack(spacing: 4) {
                    if let mark = row.mark {
                        Label(mark, systemImage: "exclamationmark.triangle")
                            .foregroundStyle(Color.orange)
                            .fixedSize()
                    }
                    Text(row.detail)
                        .foregroundStyle(.secondary)
                        .help(row.detail)
                }
                .font(.subheadline)
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            StatusLineView(line: row.status)
                .font(.subheadline)
                .fixedSize()
        }
        .frame(height: 42)
        .accessibilityElement(children: .combine)
    }
}
