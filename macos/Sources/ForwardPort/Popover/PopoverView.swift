import ForwardPortCore
import SwiftUI

struct PopoverView: View {
    static let size = CGSize(width: 380, height: 630)

    @ObservedObject var model: AppModel

    var body: some View {
        VStack(spacing: 0) {
            if model.popover.sample != nil { sampleBanner }
            if let message = model.popover.message {
                MessageView(message: message, perform: model.perform)
            } else if let list = model.popover.hostList {
                HostListView(list: list, perform: model.perform)
            }
            Divider()
            MacCheckView(model: model)
            Divider()
            HStack {
                Spacer()
                gearMenu
            }
            .padding(.horizontal, 12)
            .frame(height: 40)
        }
        .frame(width: Self.size.width, height: Self.size.height)
    }

    /// On every screen, so nobody takes the samples for real tunnels.
    private var sampleBanner: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(SampleData.banner)
                .fontWeight(.semibold)
                .fixedSize(horizontal: false, vertical: true)
            Button(SampleData.leaveTitle) { model.leaveSample() }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color.yellow.opacity(0.25))
    }

    private var gearMenu: some View {
        Menu {
            if !model.samples.isEmpty {
                Menu(SampleData.menuTitle) {
                    ForEach(model.samples) { sample in
                        Button(sample.title) { model.show(sample) }
                    }
                }
            }
            if model.popover.sample != nil {
                Button(SampleData.leaveTitle) { model.leaveSample() }
            }
            Divider()
            Button("Quit Forward Port") { model.quit() }
        } label: {
            Image(systemName: "gearshape")
        }
        .menuStyle(.button)
        .buttonStyle(.borderless)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("Settings and more")
        .accessibilityLabel("Settings and more")
    }
}
