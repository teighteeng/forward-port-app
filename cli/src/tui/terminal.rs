//! Takes the terminal over and gives it back, whatever happens in between.

use std::io::{self, IsTerminal, Stdout, Write, stdout};
use std::mem::ManuallyDrop;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crossterm::cursor::{Hide, Show};
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use crossterm::execute;
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use super::draw::{Colors, draw};
use super::view::View;

/// Its own `drop` never runs: it shows the cursor, which [`give_back`] does already, and it
/// panics when the terminal is gone.
pub struct Screen(ManuallyDrop<Terminal<CrosstermBackend<Stdout>>>);

/// Whether the terminal is ours now, for a panic in any thread.
static TAKEN: AtomicBool = AtomicBool::new(false);

pub fn is_usable() -> bool {
    io::stdin().is_terminal() && stdout().is_terminal()
}

fn is_raw() -> bool {
    // SAFETY: a plain system call into memory of the right size, which it fills if it returns 0.
    unsafe {
        let mut settings = std::mem::zeroed::<libc::termios>();
        libc::tcgetattr(libc::STDIN_FILENO, &mut settings) == 0
            && settings.c_lflag & (libc::ICANON | libc::ISIG | libc::ECHO) == 0
    }
}

fn take() -> io::Result<()> {
    TAKEN.store(true, Ordering::SeqCst);
    // After a stop that came from outside, the shell can have changed the mode behind our back.
    // Otherwise it stays as it is: a Ctrl-Z between these two would not come here as a key.
    if !is_raw() {
        let _ = disable_raw_mode();
        enable_raw_mode()?;
    }
    // Pasted text must not count as keys.
    execute!(
        stdout(),
        EnterAlternateScreen,
        Clear(ClearType::All),
        Hide,
        EnableBracketedPaste
    )
}

/// The terminal can be gone already, so nothing here may fail loudly.
fn give_back() {
    if TAKEN.swap(false, Ordering::SeqCst) {
        let _ = execute!(stdout(), DisableBracketedPaste, LeaveAlternateScreen, Show);
        let _ = disable_raw_mode();
    }
}

/// Asks the terminal to put this into its clipboard, which also works over ssh. It never says
/// whether it did. The Terminal app of macOS does not, so there it goes in directly too.
pub fn copy(text: &str) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        let _ = put_into_pasteboard(text);
    }
    let mut out = stdout();
    write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()))?;
    out.flush()
}

fn put_into_pasteboard(text: &str) -> io::Result<()> {
    let mut program = Command::new("/usr/bin/pbcopy")
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut input) = program.stdin.take() {
        input.write_all(text.as_bytes())?;
    }
    program.wait().map(drop)
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let number = (0..3).fold(0, |number, place| {
            number << 8 | usize::from(*three.get(place).unwrap_or(&0))
        });
        for place in 0..4 {
            text.push(match place <= three.len() {
                true => LETTERS[number >> (18 - 6 * place) & 63].into(),
                false => '=',
            });
        }
    }
    text
}

/// With the program of the user for this kind of address. It gets nothing of our terminal, and
/// nobody waits for it: a browser can run as long as it likes.
pub fn open_url(url: &str) -> io::Result<()> {
    let name = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(name);
    command.arg(url).process_group(0);
    command.stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn()?;
    // Else it stays as a dead process until this program ends.
    thread::Builder::new().spawn(move || child.wait()).map(drop)
}

impl Screen {
    pub fn open() -> io::Result<Self> {
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            give_back();
            hook(info);
            // Also for a panic in a thread, which would leave the others running.
            std::process::exit(101);
        }));
        let screen = Self(Self::terminal()?);
        take().inspect_err(|_| give_back())?;
        Ok(screen)
    }

    fn terminal() -> io::Result<ManuallyDrop<Terminal<CrosstermBackend<Stdout>>>> {
        Terminal::new(CrosstermBackend::new(stdout())).map(ManuallyDrop::new)
    }

    pub fn size(&self) -> io::Result<(u16, u16)> {
        self.0.size().map(|size| (size.width, size.height))
    }

    pub fn draw(&mut self, view: &View, colors: Colors) -> io::Result<()> {
        self.0
            .draw(|frame| draw(view, colors, frame.buffer_mut()))
            .map(|_| ())
    }

    /// Stops this program like Ctrl-Z does with any other, and returns after `fg`.
    pub fn suspend(&mut self) -> io::Result<()> {
        give_back();
        // To this thread only: then it has stopped before the call returns.
        // SAFETY: a plain system call.
        unsafe { libc::raise(libc::SIGTSTP) };
        self.take_again()
    }

    /// After a stop, when something else has used the terminal.
    pub fn take_again(&mut self) -> io::Result<()> {
        take()?;
        // A new one knows that nothing is drawn. Its own `clear` asks the terminal where the
        // cursor is, and the thread that waits for keys would get the answer.
        self.0 = Self::terminal()?;
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        give_back();
    }
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_is_the_usual_one() {
        let texts = [
            "",
            "f",
            "fo",
            "foo",
            "foob",
            "ssh-keygen -R \"[a]:22\"",
            "é>?",
        ];
        let expected = [
            "",
            "Zg==",
            "Zm8=",
            "Zm9v",
            "Zm9vYg==",
            "c3NoLWtleWdlbiAtUiAiW2FdOjIyIg==",
            "w6k+Pw==",
        ];
        assert_eq!(texts.map(|text| base64(text.as_bytes())), expected);
    }
}
