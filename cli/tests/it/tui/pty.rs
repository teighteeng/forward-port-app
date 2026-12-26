//! A real terminal for one program: a pty, and just enough of a terminal emulator to see the
//! screen. An escape sequence it does not know is an error.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use app::tui::text::width;

/// For slow machines. Nothing here takes that long.
pub const LIMIT: Duration = Duration::from_secs(40);

pub struct Pty {
    /// Missing after [`Pty::hang_up`].
    child: Option<Child>,
    /// The side of the person.
    main: File,
    /// The side of the program. Open, so that the settings outlive the program.
    _terminal: OwnedFd,
    screen: Arc<Mutex<Emulator>>,
    before: libc::termios,
    /// Tells the thread that reads to close its copy of `main`.
    is_closed: Arc<AtomicBool>,
}

fn size(columns: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// From either side of it. On macOS, the side of the program is dead after the program's end.
fn settings(terminal: &impl AsRawFd) -> libc::termios {
    // SAFETY: plain system calls on an open file, into memory of the right size.
    unsafe {
        let mut settings = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(terminal.as_raw_fd(), &mut settings), 0);
        settings
    }
}

/// Waits for it, but not for long.
fn has_output(main: &File) -> bool {
    let mut file = libc::pollfd {
        fd: main.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: a plain system call on one open file.
    unsafe { libc::poll(&mut file, 1, 50) == 1 }
}

impl Pty {
    /// 80x24. The program leads a session of its own, as in a new terminal window.
    pub fn start(mut command: Command) -> Pty {
        let (mut main, mut terminal) = (-1, -1);
        let mut window = size(80, 24);
        // SAFETY: both are new and belong to nobody else.
        #[allow(clippy::unnecessary_mut_passed)] // macOS wants it
        let (main, terminal) = unsafe {
            let made = libc::openpty(
                &mut main,
                &mut terminal,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut window,
            );
            assert_eq!(made, 0, "openpty: {}", std::io::Error::last_os_error());
            for file in [main, terminal] {
                libc::fcntl(file, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            (OwnedFd::from_raw_fd(main), OwnedFd::from_raw_fd(terminal))
        };
        let before = settings(&terminal);
        let side = || Stdio::from(terminal.try_clone().unwrap());
        command.stdin(side()).stdout(side()).stderr(side());
        command.env("TERM", "xterm-256color").env_remove("NO_COLOR");
        // SAFETY: only system calls that are allowed between fork and exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().expect("start in a pty");
        let screen = Arc::new(Mutex::new(Emulator::new(80, 24)));
        let main = File::from(main);
        let mut output = main.try_clone().unwrap();
        let shared = screen.clone();
        let is_closed = Arc::new(AtomicBool::new(false));
        let closed = is_closed.clone();
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            while !closed.load(Ordering::Relaxed) {
                if !has_output(&output) {
                    continue;
                }
                match output.read(&mut bytes) {
                    Ok(number @ 1..) => shared.lock().unwrap().write(&bytes[..number]),
                    _ => return,
                }
            }
        });
        Pty {
            child: Some(child),
            main,
            _terminal: terminal,
            screen,
            before,
            is_closed,
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().unwrap().id()
    }

    pub fn send(&mut self, keys: &str) {
        self.main.write_all(keys.as_bytes()).unwrap();
    }

    pub fn resize(&self, columns: u16, rows: u16) {
        let mut screen = self.screen.lock().unwrap();
        // The program answers with a whole new picture.
        screen.resize(columns, rows);
        let window = size(columns, rows);
        // SAFETY: a plain system call on an open file.
        let done = unsafe { libc::ioctl(self.main.as_raw_fd(), libc::TIOCSWINSZ as _, &window) };
        assert_eq!(done, 0);
    }

    pub fn text(&self) -> String {
        self.screen.lock().unwrap().text()
    }

    /// As every terminal reads it.
    pub fn clipboard(&self) -> Option<String> {
        let base64 = self.screen.lock().unwrap().clipboard.clone()?;
        let decoded = Command::new("/bin/sh")
            .args(["-c", "printf %s \"$0\" | openssl base64 -d -A"])
            .arg(base64)
            .output()
            .unwrap();
        Some(String::from_utf8(decoded.stdout).unwrap())
    }

    /// Everything the program has ever written, as it came.
    pub fn output(&self) -> Vec<u8> {
        self.screen.lock().unwrap().all.clone()
    }

    /// How much the program has written.
    pub fn written(&self) -> usize {
        self.screen.lock().unwrap().all.len()
    }

    pub fn is_full_screen(&self) -> bool {
        self.screen.lock().unwrap().is_full_screen
    }

    pub fn wait(&self, what: &str, done: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + LIMIT;
        loop {
            let text = self.text();
            if done(&text) {
                return text;
            }
            assert!(Instant::now() < deadline, "never {what}:\n{text}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn wait_for(&self, wanted: &str) -> String {
        self.wait(wanted, |text| text.contains(wanted))
    }

    pub fn wait_for_end(&mut self) -> ExitStatus {
        let deadline = Instant::now() + LIMIT;
        loop {
            if let Some(status) = self.child.as_mut().unwrap().try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "still runs:\n{}", self.text());
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Closes the window. The program is still there for a moment.
    pub fn hang_up(mut self) -> Child {
        self.child.take().unwrap()
    }

    pub fn is_raw(&self) -> bool {
        settings(&self.main).c_lflag & libc::ICANON == 0
    }

    /// The terminal is as the program found it.
    pub fn assert_restored(&self) {
        let after = settings(&self.main);
        assert_eq!(after.c_lflag, self.before.c_lflag);
        assert_eq!(after.c_iflag, self.before.c_iflag);
        assert_eq!(after.c_oflag, self.before.c_oflag);
        self.wait("the normal screen, with a cursor", |_| {
            let screen = self.screen.lock().unwrap();
            !screen.is_full_screen && !screen.is_cursor_hidden && !screen.is_paste_marked
        });
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.is_closed.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Emulator {
    /// The second cell of a wide letter is empty.
    cells: Vec<Vec<String>>,
    x: usize,
    y: usize,
    waiting: Vec<u8>,
    all: Vec<u8>,
    is_full_screen: bool,
    is_cursor_hidden: bool,
    is_paste_marked: bool,
    /// What the program has put there, still in base64.
    clipboard: Option<String>,
}

impl Emulator {
    fn new(columns: u16, rows: u16) -> Self {
        let mut screen = Self::default();
        screen.resize(columns, rows);
        screen
    }

    fn resize(&mut self, columns: u16, rows: u16) {
        self.cells = vec![vec![" ".to_string(); columns.into()]; rows.into()];
        (self.x, self.y) = (0, 0);
    }

    fn clear(&mut self) {
        (self.cells.iter_mut().flatten()).for_each(|cell| *cell = " ".into());
    }

    fn text(&self) -> String {
        let lines: Vec<_> = self.cells.iter().map(|row| row.concat()).collect();
        lines.join("\n")
    }

    fn write(&mut self, bytes: &[u8]) {
        self.all.extend(bytes);
        self.waiting.extend(bytes);
        let bytes = std::mem::take(&mut self.waiting);
        // The end of a letter can still be on its way.
        let whole = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(e) => std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap(),
        };
        let mut rest = whole;
        while let Some(c) = rest.chars().next() {
            let used = if c == '\u{1b}' {
                match self.escape(rest) {
                    Some(used) => used,
                    None => break,
                }
            } else {
                self.put(c);
                c.len_utf8()
            };
            rest = &rest[used..];
        }
        let used = whole.len() - rest.len();
        self.waiting = bytes[used..].to_vec();
    }

    fn put(&mut self, c: char) {
        match c {
            '\r' => self.x = 0,
            '\n' if self.y + 1 < self.cells.len() => self.y += 1,
            '\n' => {
                let row = self.cells.remove(0);
                self.cells.push(vec![" ".into(); row.len()]);
            }
            '\u{8}' => self.x = self.x.saturating_sub(1),
            '\u{7}' => {}
            _ => {
                let cells = width(&c.to_string());
                let Some(row) = self.cells.get_mut(self.y) else {
                    return;
                };
                if cells == 0 {
                    if let Some(cell) = self.x.checked_sub(1).and_then(|x| row.get_mut(x)) {
                        cell.push(c);
                    }
                    return;
                }
                for number in 0..cells {
                    if let Some(cell) = row.get_mut(self.x + number) {
                        *cell = if number == 0 { c.into() } else { String::new() };
                    }
                }
                self.x += cells;
            }
        }
    }

    /// Returns its length, or `None` when its end is not here yet.
    fn escape(&mut self, text: &str) -> Option<usize> {
        if let Some(body) = text[1..].strip_prefix("]52;c;") {
            let end = body.find('\u{7}')?;
            self.clipboard = Some(body[..end].into());
            return Some("\u{1b}]52;c;\u{7}".len() + end);
        }
        let body = text[1..].strip_prefix('[');
        let Some(body) = body else {
            assert!(
                text.len() < 2 || "\u{1b}]52;c;".starts_with(text),
                "unknown sequence {:?}",
                &text[..text.len().min(20)]
            );
            return None;
        };
        let end = body.find(|c: char| ('@'..='~').contains(&c))?;
        let (values, command) = (&body[..end], &body[end..=end]);
        let number = |place: usize, other: usize| {
            let value = values.split(';').nth(place).unwrap_or_default();
            value.parse().unwrap_or(other)
        };
        match (command, values) {
            ("H", _) => (self.y, self.x) = (number(0, 1) - 1, number(1, 1) - 1),
            ("m", _) => {}
            ("J", "2") => self.clear(),
            ("J", "" | "0") => {
                let (x, y) = (self.x, self.y);
                self.cells[y][x..]
                    .iter_mut()
                    .for_each(|cell| *cell = " ".into());
                (self.cells[y + 1..].iter_mut().flatten()).for_each(|cell| *cell = " ".into());
            }
            ("K", "" | "0") => {
                let x = self.x;
                self.cells[self.y][x..]
                    .iter_mut()
                    .for_each(|cell| *cell = " ".into());
            }
            ("h" | "l", "?1049") => {
                self.is_full_screen = command == "h";
                self.clear();
                (self.x, self.y) = (0, 0);
            }
            ("h" | "l", "?25") => self.is_cursor_hidden = command == "l",
            // Whether a letter with Meta has eight bits. The shell of macOS sends it.
            ("h" | "l", "?1034") => {}
            ("h" | "l", "?2004") => self.is_paste_marked = command == "h",
            _ => panic!("unknown sequence {:?}", &text[..end + 3]),
        }
        Some(end + 3)
    }
}
