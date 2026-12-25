import ForwardPortCore
import SwiftUI

struct PopoverView: View {
    static let size = CGSize(width: 380, height: 630)

    @ObservedObject var model: AppModel

    var body: some View {
        VStack(spacing: 0) {
            HostListView(list: .placeholder)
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

    private var gearMenu: some View {
        Menu {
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
