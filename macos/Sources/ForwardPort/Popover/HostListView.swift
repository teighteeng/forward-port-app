import ForwardPortCore
import SwiftUI

struct HostListView: View {
    let list: HostList

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(list.notice)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            Divider()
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
                Text(row.detail)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .help(row.detail)
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            HStack(spacing: 4) {
                switch row.state {
                case .connected:
                    Image(systemName: "checkmark.circle").foregroundStyle(Color.green)
                case .unreachable:
                    Image(systemName: "xmark.circle").foregroundStyle(Color.red)
                case .reachable, .notChecked:
                    EmptyView()
                }
                Text(row.stateText).foregroundStyle(.secondary)
            }
            .font(.subheadline)
            .fixedSize()
        }
        .frame(height: 42)
        .accessibilityElement(children: .combine)
    }
}
