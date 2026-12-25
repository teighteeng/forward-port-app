import ForwardPortCore
import SwiftUI

struct PopoverView: View {
    static let size = CGSize(width: 380, height: 630)

    @ObservedObject var model: AppModel

    var body: some View {
        // Made once for all of this, because it looks at every port and tunnel.
        let host = model.popover.hostDetail
        return VStack(spacing: 0) {
            if model.popover.sample != nil { sampleBanner }
            if let notice = model.popover.notice {
                NoticeView(notice: notice, perform: model.perform)
                Divider()
            }
            screen(host).frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider()
            MacCheckView(model: model)
            Divider()
            footer(host)
        }
        .frame(width: Self.size.width, height: Self.size.height)
    }

    @ViewBuilder
    private func screen(_ host: HostDetail?) -> some View {
        if let message = model.popover.message {
            MessageView(message: message, perform: model.perform)
        } else if let host {
            HostDetailView(model: model, host: host)
        } else if let list = model.popover.tunnelList {
            TunnelListView(model: model, list: list)
        } else if let list = model.popover.hostList {
            HostListView(list: list, filter: $model.popover.hostFilter, perform: model.perform)
        }
    }

    private func footer(_ host: HostDetail?) -> some View {
        HStack(spacing: 12) {
            if let host, let scanned = host.scanned {
                ScanAgeView(model: model, scanned: scanned)
                Spacer(minLength: 0)
                IconButton(symbol: "arrow.clockwise", label: HostDetail.scanLabel) {
                    model.perform(host.scanAgain)
                }
            } else {
                if let add = model.popover.addHost {
                    Button(add.title) { model.perform(add.command) }
                        .buttonStyle(.borderless)
                        .disabled(!add.isEnabled)
                        .accessibilityHint(add.why ?? "")
                    if let why = add.why {
                        Text(why)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                    }
                }
                Spacer(minLength: 0)
            }
            gearMenu
        }
        .padding(.horizontal, 12)
        .frame(height: 40)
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
            Button("Settings…") { model.perform(.openSettings) }
            Divider()
            if !model.samples.isEmpty {
                Menu(SampleData.menuTitle) {
                    ForEach(model.samples) { sample in
                        Button(sample.title) { model.show(sample) }
                    }
                }
                Menu(SampleData.windowsTitle) {
                    ForEach(model.sampleWindows) { sample in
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

/// "Scanned 8 s ago". Only this text is drawn again every second, and only while the popover
/// is on screen: its views stay alive when it closes.
private struct ScanAgeView: View {
    @ObservedObject var model: AppModel
    let scanned: HostDetail.ScanAge

    var body: some View {
        if model.popover.isShown {
            TimelineView(.periodic(from: .now, by: 1)) { context in text(at: context.date) }
        } else {
            text(at: .now)
        }
    }

    private func text(at date: Date) -> some View {
        Text(scanned.text(now: model.popover.now(date)))
            .font(.subheadline)
            .monospacedDigit()
            .foregroundStyle(.secondary)
    }
}
