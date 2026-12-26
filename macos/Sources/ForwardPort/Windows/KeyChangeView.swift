import ForwardPortCore
import SwiftUI

/// The key of a server is not the saved one. Nothing here accepts it.
struct KeyChangeView: View {
    let change: KeyChangeWindow
    let perform: (Command) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            WindowHeading(title: change.title, isWarning: true)
            Text(change.text)
            ForEach(change.fingerprints, id: \.label) { FactView(fact: $0) }
            Text(change.advice)
            FactView(fact: change.command)
            if let problem = change.problem { WarningView(text: problem) }
            if let opens = change.opens { WarningView(text: opens) }
            HStack(spacing: 8) {
                if change.isTrying { BusyView(text: KeyChangeWindow.trying) }
                Spacer(minLength: 0)
                ChoicesView(choices: change.choices, perform: perform)
            }
        }
    }
}
