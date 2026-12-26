//! Puts a [`View`] on the screen. It knows columns, frames and colours, and decides nothing:
//! every word and every row comes from the view.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};

use super::text::{cut_end, cut_middle, width};
use super::view::{
    AllLine, AllPane, Block, Body, DetailBody, DetailPane, DialogBox, DialogLine, FilterLine, Hint,
    HostLine, HostsPane, Layout, PortRow, Ports, TunnelRow, Tunnels, View,
};
use super::words::{Status, Tone, help};

/// Everything is readable without colour too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    On,
    /// `NO_COLOR` is set.
    Off,
}

pub fn draw(view: &View, colors: Colors, buffer: &mut Buffer) {
    let mut canvas = Canvas { buffer, colors };
    let high = usize::from(view.height);
    match &view.body {
        Body::Plain(block) => canvas.block(block, 0, 0),
        Body::Message { title, block } => {
            let below = view.keys.len().max(1) + view.notice.len();
            let frame = Frame {
                x: 0,
                width: view.width.into(),
                height: high.saturating_sub(below),
                focused: false,
            };
            canvas.frame(&frame, title);
            canvas.block(block, 0, 1);
        }
        Body::Panes { hosts, detail } => {
            if let Some(hosts) = hosts {
                canvas.hosts(hosts);
            }
            if let Some(detail) = detail {
                canvas.detail(detail);
            }
        }
        Body::All(pane) => canvas.all(pane),
    }
    let keys = high.saturating_sub(view.keys.len().max(1));
    for (number, line) in view.notice.iter().enumerate() {
        let y = keys.saturating_sub(view.notice.len()) + number;
        if number == 0 && view.notice_is_warning {
            canvas.put(1, y, "!", canvas.warning());
        }
        canvas.put(3, y, line, canvas.bold());
    }
    canvas.keys(&view.keys, 0, keys);
    if let Some(dialog) = &view.dialog {
        canvas.dialog(dialog);
    }
}

struct Canvas<'a> {
    buffer: &'a mut Buffer,
    colors: Colors,
}

#[derive(Clone, Copy)]
struct Frame {
    x: usize,
    width: usize,
    height: usize,
    focused: bool,
}

impl Frame {
    /// The column after the last one for text, one before the frame.
    fn end(&self) -> usize {
        self.x + self.width.saturating_sub(2)
    }
}

impl Canvas<'_> {
    // Styles

    fn color(&self, color: Color) -> Style {
        match self.colors {
            Colors::On => Style::new().fg(color),
            Colors::Off => Style::new(),
        }
    }

    fn bold(&self) -> Style {
        Style::new().add_modifier(Modifier::BOLD)
    }

    fn key(&self) -> Style {
        self.color(Color::Cyan).add_modifier(Modifier::BOLD)
    }

    fn warning(&self) -> Style {
        self.color(Color::Yellow).add_modifier(Modifier::BOLD)
    }

    fn line(&self, focused: bool) -> Style {
        self.color(if focused {
            Color::Cyan
        } else {
            Color::DarkGray
        })
    }

    fn tone(&self, tone: Tone) -> Style {
        match tone {
            Tone::Plain => Style::new(),
            Tone::Good => self.color(Color::Green),
            Tone::Warning => self.color(Color::Yellow),
            Tone::Bad => self.color(Color::Red),
        }
    }

    // Parts

    /// Nothing outside the screen. Returns the column after the text.
    fn put(&mut self, x: usize, y: usize, text: &str, style: Style) -> usize {
        let area = self.buffer.area;
        if x < area.width.into() && y < area.height.into() {
            let room = usize::from(area.width) - x;
            self.buffer
                .set_stringn(x as u16, y as u16, text, room, style);
        }
        x + width(text)
    }

    /// Ends before the column `end`.
    fn put_right(&mut self, end: usize, y: usize, text: &str, style: Style) {
        self.put(end.saturating_sub(width(text)), y, text, style);
    }

    fn put_status(&mut self, end: usize, y: usize, status: &Status) {
        self.put_right(end, y, &status.text, self.tone(status.tone));
    }

    /// The selected row. Its colours go, because not all of them are readable in reverse.
    fn reverse(&mut self, x: usize, y: usize, cells: usize) {
        for x in x..x + cells {
            if let Some(cell) = self.buffer.cell_mut((x as u16, y as u16)) {
                cell.fg = Color::Reset;
                cell.modifier.insert(Modifier::REVERSED);
            }
        }
    }

    fn rule(&mut self, frame: &Frame, y: usize, ends: [&str; 2]) {
        let line = "─".repeat(frame.width.saturating_sub(2));
        let text = format!("{}{line}{}", ends[0], ends[1]);
        self.put(frame.x, y, &text, self.line(frame.focused));
    }

    fn frame(&mut self, frame: &Frame, title: &str) {
        if frame.height < 2 {
            return;
        }
        self.rule(frame, 0, ["┌", "┐"]);
        for y in 1..frame.height - 1 {
            let line = self.line(frame.focused);
            self.put(frame.x, y, "│", line);
            self.put(frame.x + frame.width - 1, y, "│", line);
        }
        self.rule(frame, frame.height - 1, ["└", "┘"]);
        let title = cut_middle(title, frame.width.saturating_sub(6));
        self.put(frame.x + 2, 0, &format!(" {title} "), self.bold());
    }

    /// Text in a line of the frame, at its right end.
    fn in_rule(&mut self, frame: &Frame, y: usize, text: &str, style: Style) {
        self.put_right(frame.end(), y, &format!(" {text} "), style);
    }

    fn block(&mut self, block: &Block, x: usize, y: usize) {
        let x = x + block.margin;
        let mut y = y + block.top;
        for line in &block.title {
            self.put(x, y, line, self.bold());
            y += 1;
        }
        y += usize::from(!block.is_tight);
        for line in block.text.iter().chain(&block.quote) {
            self.put(x, y, line, Style::new());
            y += 1;
        }
    }

    fn banner(&mut self, frame: &Frame, y: usize, lines: &[(bool, String)]) {
        for (number, (is_start, line)) in lines.iter().enumerate() {
            if *is_start {
                self.put(frame.x + 1, y + number, "!", self.warning());
            }
            let style = self.tone(Tone::Warning);
            self.put(frame.x + 3, y + number, line, style);
        }
    }

    fn filter(&mut self, frame: &Frame, y: usize, filter: &FilterLine) {
        self.put(frame.x + 3, y, "/", self.key());
        let text = cut_middle(&filter.text, frame.width.saturating_sub(8));
        let end = self.put(frame.x + 5, y, &text, Style::new());
        if filter.typing {
            self.reverse(end, y, 1);
        }
    }

    fn mark(&mut self, frame: &Frame, y: usize) {
        self.put(frame.x + 1, y, ">", self.key());
    }

    fn keys(&mut self, rows: &[Vec<Hint>], x: usize, y: usize) {
        for (number, row) in rows.iter().enumerate() {
            let mut x = x + 1;
            for hint in row {
                x = self.put(x, y + number, hint.key, self.key());
                x = self.put(x + 1, y + number, hint.label, Style::new()) + 2;
            }
        }
    }

    // Panes

    fn hosts(&mut self, pane: &HostsPane) {
        let frame = Frame {
            x: 0,
            width: pane.width,
            height: pane.height,
            focused: pane.focused,
        };
        self.frame(&frame, &pane.title);
        let mut y = 1;
        self.banner(&frame, y, &pane.banner);
        if !pane.banner.is_empty() {
            y += pane.banner.len() + 1;
        }
        if let Some(filter) = &pane.filter {
            self.filter(&frame, y, filter);
            y += 2;
        }
        if let Some(message) = &pane.message {
            self.block(message, 0, y);
        }
        for (number, row) in pane.rows.iter().enumerate() {
            self.host(&frame, y + number, row);
        }
        if let Some(above) = &pane.above {
            self.in_rule(&frame, 0, &above.text, self.tone(above.tone));
        }
        if let Some(below) = &pane.below {
            let y = pane.height.saturating_sub(1);
            self.in_rule(&frame, y, &below.text, self.tone(below.tone));
        }
    }

    fn host(&mut self, frame: &Frame, y: usize, row: &HostLine) {
        match row {
            HostLine::Blank => {}
            HostLine::Heading(text) => {
                self.put(2, y, text, self.bold());
            }
            HostLine::Host {
                name,
                marked,
                status,
                current,
            } => {
                let room = frame.width.saturating_sub(6 + width(&status.text));
                let style = if *current { self.bold() } else { Style::new() };
                self.put(3, y, &cut_middle(name, room), style);
                self.put_status(frame.end(), y, status);
                if *marked {
                    self.put(2, y, "!", self.warning());
                }
                if *current {
                    self.mark(frame, y);
                    if frame.focused {
                        self.reverse(1, y, frame.width - 2);
                    }
                }
            }
        }
    }

    fn detail(&mut self, pane: &DetailPane) {
        let frame = Frame {
            x: pane.x,
            width: pane.width,
            height: pane.height,
            focused: pane.focused,
        };
        self.frame(&frame, &pane.title);
        let room = (pane.width).saturating_sub(width(&pane.status.text) + 6);
        let login = cut_middle(&pane.login, room);
        self.put(frame.x + 2, 1, &login, Style::new());
        self.put_status(frame.end(), 1, &pane.status);
        let mut y = 2;
        if !pane.banner.is_empty() {
            self.rule(&frame, y, ["├", "┤"]);
            self.banner(&frame, y + 1, &pane.banner);
            y += 1 + pane.banner.len();
        }
        self.rule(&frame, y, ["├", "┤"]);
        match &pane.body {
            DetailBody::Message(message) => self.block(message, frame.x, y + 1),
            DetailBody::Lists { tunnels, ports } => {
                let y = self.tunnels(&frame, y, tunnels, pane.is_tiny);
                if let Some(ports) = ports {
                    self.ports(&frame, y, ports, pane.is_tiny);
                }
            }
        }
    }

    /// Returns the row after it.
    fn tunnels(&mut self, frame: &Frame, y: usize, tunnels: &Tunnels, is_tiny: bool) -> usize {
        let after = self.put(frame.x + 2, y, &format!(" {} ", tunnels.title), self.bold());
        if tunnels.is_short {
            self.parts(after + 1, y, &tunnels.more);
            return y + 1;
        }
        let mut y = y + 1;
        if let Some(empty) = tunnels.empty {
            self.put(frame.x + 3, y, empty, Style::new());
        } else {
            self.put(frame.x + 3, y, "This machine", Style::new());
            self.put(frame.x + Self::SERVER, y, "Server", Style::new());
            let head = if is_tiny { "State" } else { "Tunnel" };
            self.put_right(frame.end(), y, head, Style::new());
        }
        y += 1;
        for row in &tunnels.rows {
            self.tunnel(frame, y, row, is_tiny);
            for line in &row.notice {
                y += 1;
                self.put(frame.x + 5, y, line, Style::new());
            }
            y += 1;
        }
        // The frame is the rule when nothing is below.
        let has_more_below = y + 2 < frame.height;
        if has_more_below {
            self.rule(frame, y, ["├", "┤"]);
            self.put(frame.x + 3, y + 1, &tunnels.footer, Style::new());
        }
        let line = if has_more_below { y } else { frame.height - 1 };
        self.more(frame, line, &tunnels.more);
        y + 1
    }

    /// At the right end of a line.
    fn more(&mut self, frame: &Frame, y: usize, parts: &[Status]) {
        let texts: Vec<_> = parts.iter().map(|part| part.text.as_str()).collect();
        let cells = width(&texts.join(", ")) + 2;
        self.parts(frame.end().saturating_sub(cells), y, parts);
    }

    fn parts(&mut self, x: usize, y: usize, parts: &[Status]) {
        if parts.is_empty() {
            return;
        }
        let mut x = self.put(x, y, " ", Style::new());
        for (number, part) in parts.iter().enumerate() {
            if number > 0 {
                x = self.put(x, y, ", ", Style::new());
            }
            x = self.put(x, y, &part.text, self.tone(part.tone));
        }
        self.put(x, y, " ", Style::new());
    }

    /// The column of the server's port, in the pane.
    const SERVER: usize = 22;

    fn ports_of(&mut self, frame: &Frame, y: usize, row: &TunnelRow) {
        self.put(frame.x + 3, y, &cut_end(&row.left, 15), Style::new());
        self.put(frame.x + 19, y, row.arrow, self.key());
        self.put(frame.x + Self::SERVER, y, &row.server_port, Style::new());
    }

    fn tunnel(&mut self, frame: &Frame, y: usize, row: &TunnelRow, is_tiny: bool) {
        let middle = frame.x + Self::SERVER + 6;
        self.ports_of(frame, y, row);
        let end = frame.end();
        let (mut text, mut status) = (row.middle.text.clone(), row.status.text.clone());
        if row.middle_is_warning && !is_tiny {
            status = cut_end(&status, end.saturating_sub(middle + width(&text) + 1));
        }
        let start = end.saturating_sub(width(&status));
        text = cut_end(&text, start.saturating_sub(middle + 1));
        // There is no room for it. The status says who can connect, if that can be anyone.
        if !is_tiny {
            self.put(middle, y, &text, self.tone(row.middle.tone));
        }
        self.put(start, y, &status, self.tone(row.status.tone));
        if row.current {
            self.mark(frame, y);
            self.reverse(frame.x + 1, y, frame.width - 2);
        }
    }

    /// The columns of the program and of the host.
    const MIDDLE: usize = 28;
    const HOST: usize = 42;

    fn all(&mut self, pane: &AllPane) {
        let frame = Frame {
            x: 0,
            width: pane.width,
            height: pane.height,
            focused: true,
        };
        self.frame(&frame, &pane.title);
        let mut y = 1;
        self.banner(&frame, y, &pane.banner);
        if !pane.banner.is_empty() {
            y += pane.banner.len() + 1;
        }
        if let Some(filter) = &pane.filter {
            self.filter(&frame, y, filter);
            y += 1;
        }
        if let Some(message) = &pane.message {
            return self.block(message, 0, y);
        }
        self.put(3, y, "This machine", Style::new());
        self.put(Self::SERVER, y, "Server", Style::new());
        let host = match pane.layout {
            Layout::TwoPanes => Some(Self::HOST),
            Layout::OnePane => Some(Self::MIDDLE + 1),
            Layout::Tiny => None,
        };
        if let Some(host) = host {
            self.put(host, y, "Host", Style::new());
        }
        let head = match pane.layout {
            Layout::TwoPanes => "Tunnel",
            _ => "State",
        };
        self.put_right(frame.end(), y, head, Style::new());
        for line in &pane.lines {
            y += 1;
            match line {
                AllLine::Heading(text) => {
                    self.put(2, y, text, self.bold());
                }
                AllLine::Tunnel { row, host } => {
                    self.tunnel_of(&frame, y, pane.layout, row, host);
                }
            }
        }
        let rule = pane.height.saturating_sub(2 + pane.footer.len());
        self.rule(&frame, rule, ["├", "┤"]);
        self.more(&frame, rule, &pane.more);
        for (number, line) in pane.footer.iter().enumerate() {
            let style = if number == 0 {
                self.bold()
            } else {
                Style::new()
            };
            let line = cut_end(line, frame.width.saturating_sub(6));
            self.put(3, rule + 1 + number, &line, style);
        }
    }

    fn tunnel_of(&mut self, frame: &Frame, y: usize, layout: Layout, row: &TunnelRow, host: &str) {
        self.ports_of(frame, y, row);
        match layout {
            Layout::TwoPanes => {
                let middle = cut_end(&row.middle.text, Self::HOST - Self::MIDDLE - 1);
                self.put(Self::MIDDLE, y, &middle, self.tone(row.middle.tone));
                // As wide as the longest status, with a blank.
                let room = frame.width.saturating_sub(Self::HOST + 15);
                self.put(Self::HOST, y, &cut_middle(host, room), Style::new());
            }
            Layout::OnePane => {
                let room = frame.width.saturating_sub(43);
                let host = cut_middle(host, room);
                self.put(Self::MIDDLE + 1, y, &host, Style::new());
            }
            // The line below the list has it.
            Layout::Tiny => {}
        }
        self.put_status(frame.end(), y, &row.status);
        if row.current {
            self.mark(frame, y);
            self.reverse(1, y, frame.width - 2);
        }
    }

    fn ports(&mut self, frame: &Frame, mut y: usize, ports: &Ports, is_tiny: bool) {
        if ports.focused {
            self.put(frame.x + 1, y, "*", self.bold());
        }
        let mut x = frame.x + 2;
        for (tab, is_shown) in &ports.tabs {
            let style = if *is_shown { self.bold() } else { Style::new() };
            x = self.put(x, y, tab, style) + usize::from(!is_tiny);
        }
        y += 1;
        if let Some(filter) = &ports.filter {
            self.filter(frame, y, filter);
            y += 1;
        }
        if let Some(message) = &ports.message {
            self.block(message, frame.x, y);
        }
        for (number, row) in ports.rows.iter().enumerate() {
            self.port(frame, y + number, row, is_tiny);
        }
        if let Some(system) = &ports.system {
            let text = cut_end(system, frame.width.saturating_sub(6));
            self.put(frame.x + 3, y + ports.rows.len(), &text, Style::new());
        }
        let rule = frame.height.saturating_sub(3);
        self.rule(frame, rule, ["├", "┤"]);
        if let Some(range) = &ports.range {
            self.in_rule(frame, rule, range, Style::new());
        }
        let footer = cut_middle(&ports.footer, frame.width.saturating_sub(6));
        self.put(frame.x + 3, rule + 1, &footer, Style::new());
    }

    fn port(&mut self, frame: &Frame, y: usize, row: &PortRow, is_tiny: bool) {
        let end = frame.end();
        let tunnel = row.tunnel.as_ref();
        let tunnel_start = tunnel.map_or(end, |tunnel| end - width(&tunnel.text).min(end));
        let address_cells = frame.width.saturating_sub(41).clamp(9, 15);
        let program_cells = match is_tiny {
            true => frame.width,
            false => frame.width.saturating_sub(27 + address_cells),
        };
        let program = frame.x + 10;
        self.put_right(program - 2, y, &row.port, self.bold());
        let room = program_cells.min(tunnel_start.saturating_sub(program + 1));
        self.put(program, y, &cut_end(&row.program, room), Style::new());

        let start = program + program_cells + 1;
        // Else it is in the line below the list.
        let has_room = |cells| tunnel.is_none() || start + cells < tunnel_start;
        let address = cut_middle(&row.address, address_cells - width(&row.more_addresses));
        let address = format!("{address}{}", row.more_addresses);
        if !is_tiny && has_room(width(&address)) {
            self.put(start, y, &address, Style::new());
        }
        if let Some(tunnel) = tunnel {
            self.put_status(end, y, tunnel);
        }
        if row.current {
            self.mark(frame, y);
            self.reverse(frame.x + 1, y, frame.width - 2);
        }
    }

    fn dialog(&mut self, dialog: &DialogBox) {
        let height = dialog.lines.len() + dialog.keys.len() + 2;
        let (x, y, wide) = (dialog.x, dialog.y, dialog.width);
        let line = match dialog.is_warning {
            true => self.color(Color::Yellow),
            false => self.color(Color::Cyan),
        };
        let rule = "─".repeat(wide.saturating_sub(2));
        for y in y..y + height {
            // A wide letter that the edge would cut in half goes.
            let before = (x.saturating_sub(1) as u16, y as u16);
            if let Some(cell) = self.buffer.cell_mut(before)
                && width(cell.symbol()) > 1
            {
                cell.set_symbol(" ");
            }
            self.put(x, y, &" ".repeat(wide), Style::reset());
            self.put(x, y, "│", line);
            self.put(x + wide - 1, y, "│", line);
        }
        self.put(x, y, &format!("┌{rule}┐"), line);
        self.put(x, y + height - 1, &format!("└{rule}┘"), line);
        // The count of the lines above is in the same line.
        let count = match dialog.above {
            0 => 0,
            above => width(&format!(" {above} more above ")) + 1,
        };
        let title = cut_end(&dialog.title, wide.saturating_sub(6 + count));
        let style = line.add_modifier(Modifier::BOLD);
        self.put(x + 2, y, &format!(" {title} "), style);

        let out_of_sight = [
            (dialog.above, "more above", y),
            (dialog.below, "more below", y + height - 1),
        ];
        for (number, text, y) in out_of_sight {
            if number > 0 {
                let text = format!(" {number} {text} ");
                self.put_right(x + wide - 2, y, &text, self.bold());
            }
        }

        for (number, content) in dialog.lines.iter().enumerate() {
            let y = y + 1 + number;
            match content {
                DialogLine::Blank => {}
                DialogLine::Text(text) => {
                    self.put(x + 2, y, text, Style::new());
                }
                DialogLine::Strong(text) => {
                    self.put(x + 2, y, text, self.bold());
                }
                DialogLine::Problem(text) => {
                    let style = self.color(Color::Red).add_modifier(Modifier::BOLD);
                    self.put(x + 2, y, text, style);
                }
                DialogLine::Help { left, right } => {
                    for (x, line) in [(x + 3, left), (x + 38, right)] {
                        match line {
                            None => {}
                            Some(help::Line::Heading(text)) => {
                                self.put(x, y, text, self.bold());
                            }
                            Some(help::Line::Sign(sign, text)) => {
                                self.put(x, y, sign, self.key());
                                self.put(x + 11, y, text, Style::new());
                            }
                        }
                    }
                }
                DialogLine::Row {
                    text,
                    value,
                    current,
                } => {
                    let style = if *current { self.bold() } else { Style::new() };
                    if *current {
                        self.put(x + 2, y, ">", self.key());
                    }
                    self.put(x + 4, y, text, style);
                    self.put_right(x + 2 + DialogLine::ROW.min(wide - 4), y, value, style);
                }
                DialogLine::Field {
                    label,
                    value,
                    width,
                } => {
                    let field = self.put(x + 2, y, label, Style::new()) + 1;
                    self.put(field + 1, y, value, Style::new());
                    self.reverse(field, y, *width);
                }
            }
        }
        self.keys(&dialog.keys, x + 1, y + 1 + dialog.lines.len());
    }
}
