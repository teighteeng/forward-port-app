import ForwardPortCore
import SwiftUI

struct QuitView: View {
    let quit: QuitWindow
    let perform: (Command) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            WindowHeading(title: quit.title)
            // By place: two ports may read the same.
            ForEach(Array(quit.warnings.enumerated()), id: \.offset) { _, warning in
                WarningView(text: warning).fontWeight(.semibold)
            }
            if quit.isBusy { BusyView(text: quit.text) } else { Text(quit.text) }
            if !quit.sshText.isEmpty { QuoteView(lines: quit.sshText) }
            ChoicesView(choices: quit.choices, perform: perform)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
    }
}
