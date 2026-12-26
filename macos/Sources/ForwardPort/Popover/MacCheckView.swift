import ForwardPortCore
import SwiftUI

/// Only for the first try on the Mac (`macos/mac-check.sh`); it goes away with that check.
struct MacCheckView: View {
    @ObservedObject var model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(MacCheck.title).fontWeight(.semibold)
            Picker("Icon", selection: $model.status.afterUpdate) {
                ForEach(MenuBarStatus.allCases, id: \.self) { status in
                    Text(status.name).tag(status)
                }
            }
            .pickerStyle(.segmented)
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Button(MacCheck.button) { model.runMacCheck() }
                    .disabled(model.checkDone)
                Text(model.checkMessage)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}
