@testable import ForwardPortCore

/// The screens as plain text: for tests that look at all words on a screen, and to read what
/// a screen says without a Mac (`FWD_DRAW=state-main swift test --filter testDraw`).
enum Drawing {
    static func text(_ list: HostList) -> String {
        var lines = list.banners.map { "(!) \($0.text) \(choices([$0.choice].compactMap { $0 }))" }
        if let tunnels = list.tunnels { lines.append("Tunnels: \(text(tunnels))") }
        for section in list.sections {
            lines.append("# \(section.title)")
            for row in section.rows {
                let mark = row.mark.map { "[! \($0)] " } ?? ""
                lines.append("  \(row.name) | \(mark)\(row.detail) | \(text(row.status))")
            }
        }
        lines += list.message.map(text) ?? []
        return lines.joined(separator: "\n")
    }

    static func text(_ host: HostDetail) -> String {
        var lines = [
            "\(host.name) | \(host.login) | \(text(host.status)) | \(menu(host.menu))"
        ]
        if let tunnels = host.tunnels {
            lines += tunnels.rows.flatMap(text)
            lines += [tunnels.empty, tunnels.showAll?.title].compactMap { $0 }
        }
        if !host.tabs.isEmpty {
            lines.append(
                host.tabs.map { $0.side == host.side ? "[\($0.title)]" : $0.title }
                    .joined(separator: " "))
        }
        lines += host.notes
        lines += host.typePort.map { [choices([$0])] } ?? []
        lines += host.form.map(text) ?? []
        switch host.body {
        case .message(let message): lines += text(message)
        case .byNumber(let form):
            lines += [form.title, form.text] + form.sshText.map { "> \($0)" }
            lines.append(
                choices(form.others) + (form.forwardIsDefault ? " [<\(form.confirm)>]" : ""))
        case .ports(let ports):
            for row in ports.rows {
                let action = row.tunnel.map(text) ?? "\(row.main?.title ?? "") \(menu(row.menu))"
                lines.append("  \(row.port) \(row.program) | \(row.detail) | \(action)")
                lines += row.form.map(text) ?? []
            }
            lines += [ports.system?.title].compactMap { $0 }
        }
        lines += host.scanned.map { [$0.text(now: Fixtures.now)] } ?? []
        return lines.joined(separator: "\n")
    }

    static func text(_ list: TunnelList) -> String {
        var lines = ["Tunnels of \(list.scope.title)"]
        for section in list.sections {
            lines.append("# \(section.title)")
            for row in section.rows {
                lines.append("  \(row.hostName) | \(row.flags)")
                lines += text(row)
            }
        }
        lines += list.message.map(text) ?? []
        return lines.joined(separator: "\n")
    }

    static func text(_ row: TunnelRow) -> [String] {
        let arrow = row.pointsToServer ? "->" : "<-"
        let left = "\(row.thisMac.address) (\(text(row.thisMac.line)))"
        let right = "\(row.server.address) (\(text(row.server.line)))"
        let main = choices([row.main].compactMap { $0 })
        var lines = ["  \(left) \(arrow) \(right) \(main) \(menu(row.menu))"]
        if let notice = row.notice { lines.append("    \(notice)") }
        lines += row.sshText.map { "    > \($0)" }
        if !row.noticeChoices.isEmpty { lines.append("    " + choices(row.noticeChoices)) }
        lines += row.form.map(text) ?? []
        return lines
    }

    static func text(_ form: PortForm) -> [String] {
        let field = form.field.map { " \($0.label): \($0.value)" } ?? ""
        let confirm = form.confirmIsDefault ? "<\(form.confirm)>" : form.confirm
        return ["    ? \(form.isWarning ? "(!) " : "")\(form.text)\(field) [\(confirm)]"]
    }

    static func text(_ message: Message) -> [String] {
        [message.title, message.text] + message.sshText.map { "> \($0)" }
            + (message.choices.isEmpty ? [] : [choices(message.choices)])
    }

    static func text(_ window: LoginWindow) -> [String] {
        var lines = [window.title, window.text]
        if let touch = window.touch { lines.append("(!) \(touch)") }
        if let quote = window.quote { lines.append(quote.title) }
        for line in window.quote?.lines ?? [] { lines.append("> \(line)") }
        if let fact = window.fingerprint { lines.append("\(fact.label): \(fact.value)") }
        if let field = window.field { lines.append("\(field): ____") }
        if let problem = window.problem { lines.append("(!) \(problem)") }
        if let warning = window.warning { lines.append("(!) \(warning)") }
        if let note = window.note { lines.append(note) }
        var buttons = choices(window.choices)
        if let send = window.send { buttons += " [<\(send)>]" }
        lines.append(buttons)
        return lines
    }

    static func text(_ window: KeyChangeWindow) -> [String] {
        var lines = [window.title, window.text]
        for fact in window.fingerprints { lines.append("\(fact.label): \(fact.value)") }
        lines.append("\(window.command.label): \(window.command.value)")
        lines.append(window.advice)
        if let problem = window.problem { lines.append("(!) \(problem)") }
        lines.append(choices(window.choices))
        return lines
    }

    static func text(_ window: QuitWindow) -> [String] {
        var lines = [window.title]
        for warning in window.warnings { lines.append("(!) \(warning)") }
        lines.append(window.text)
        for line in window.sshText { lines.append("> \(line)") }
        lines.append(choices(window.choices))
        return lines
    }

    static func text(_ window: SettingsWindow) -> [String] {
        func text(_ item: SettingsWindow.Switch) -> [String] {
            ["[\(item.isOn ? "x" : " ")] \(item.title)", "    \(item.note)"]
        }
        var lines = [SettingsWindow.title]
        if let problem = window.problem { lines.append("(!) \(problem.text)") }
        lines += text(window.login)
        if let warning = window.loginWarning { lines.append("(!) \(warning)") }
        lines += window.loginChoice.map { [choices([$0])] } ?? []
        if let problem = window.loginProblem { lines.append("(!) \(problem.text)") }
        guard let daemon = window.daemon else { return lines + [SettingsWindow.noDaemon] }
        let times = daemon.scanTimes.map {
            $0.seconds == daemon.scanEvery ? "<\($0.title)>" : $0.title
        }
        lines.append("\(SettingsWindow.Daemon.scanTitle): \(times.joined(separator: " "))")
        lines += text(daemon.reconnect)
        lines.append(SettingsWindow.Daemon.hiddenTitle)
        if daemon.hidden.isEmpty { lines.append(SettingsWindow.Daemon.noneHidden) }
        return lines + daemon.hidden.map { "  \($0.name) \(choices([$0.show]))" }
    }

    static func text(_ window: AddHostWindow, _ input: NewHostInput) -> [String] {
        var lines = [AddHostWindow.title, AddHostWindow.text]
        for (label, field, value) in [
            (AddHostWindow.name, .name, input.name),
            (AddHostWindow.address, .address, input.address),
            (AddHostWindow.port, .port, input.port), (AddHostWindow.user, .user, input.user),
            (AddHostWindow.keyFile, .keyFile, input.keyFile),
            (AddHostWindow.jumpHost, .jumpHost, input.jumpHost ?? "None"),
        ] as [(String, HostField, String)] {
            lines.append("\(label): \(value)")
            if let problem = window.problem(field) { lines.append("    (!) \(problem)") }
        }
        if let problem = window.problem { lines.append("(!) \(problem.text)") }
        return lines + [choices(window.choices)]
    }

    static func text(_ line: StatusLine) -> String {
        let sign =
            switch line.sign {
            case .check: "v "
            case .warning: "! "
            case .cross: "x "
            case .waiting: "~ "
            case .off: "- "
            case .key: "key "
            case nil: ""
            }
        return sign + line.text
    }

    private static func choices(_ choices: [Choice]) -> String {
        choices.map { $0.isDefault ? "[<\($0.title)>]" : "[\($0.title)]" }.joined(separator: " ")
    }

    private static func menu(_ menu: [MenuEntry]) -> String {
        let entries = menu.compactMap { entry -> String? in
            if case .unavailable(let title, let why) = entry { return "x \(title) (\(why))" }
            guard case .item(let title, _, let isOn) = entry else { return nil }
            return (isOn == true ? "*" : "") + title
        }
        return "{" + entries.joined(separator: "; ") + "}"
    }
}
