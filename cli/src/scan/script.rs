//! Asks a machine for its ports with whatever tool it has: one script that looks for the tools
//! and says before each answer which one it is from.

use crate::proto::ForeignText;
use crate::proto::state::Scan;
use crate::ssh::run::{Output, RunError};

#[derive(Clone, Copy)]
pub enum Question {
    /// The ports that listen, with program names where a tool shows them.
    Listening,
    /// The connections of this port. A tool can answer with those of every port.
    Connections(u16),
}

/// Who gave an answer, and in which form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tool {
    Ss,
    /// `netstat` on Linux, from net-tools or BusyBox.
    LinuxNetstat,
    /// `netstat` on macOS and the BSDs.
    BsdNetstat,
    /// Only on macOS, for a `netstat` that sees nothing.
    Nettop,
    Lsof,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Ss => "ss",
            Self::LinuxNetstat => "linux-netstat",
            Self::BsdNetstat => "bsd-netstat",
            Self::Nettop => "nettop",
            Self::Lsof => "lsof",
        }
    }

    fn of_marker(line: &str) -> Option<Self> {
        let name = line.strip_prefix("fwd-scan-tool ")?;
        let tools = [
            Self::Ss,
            Self::LinuxNetstat,
            Self::BsdNetstat,
            Self::Nettop,
            Self::Lsof,
        ];
        tools.into_iter().find(|tool| tool.name() == name)
    }
}

/// What one tool printed.
#[derive(Debug, PartialEq)]
pub struct Part {
    pub tool: Tool,
    pub lines: Vec<String>,
    /// The system hides the sockets of other users from it.
    pub is_partial: bool,
}

/// Goes to the shell as input, so that no login shell has to understand its quotes. The marks
/// tell our lines from what the login shell writes, and show that nothing is cut off.
///
/// The first tool that is installed answers. When it fails, the scan has failed: another tool
/// would show other things, and a difference between two scans has to come from the ports. The
/// attempts with other options are for old and small versions of the same tool: without the
/// first option, a long IPv6 address is cut.
pub fn text(question: Question) -> String {
    let (ss, linux, bsd_names, lsof) = match question {
        Question::Listening => (
            "ss -ltnp".to_string(),
            ["-ltnpW", "-ltnp", "-ltn"].as_slice(),
            // It ends with 1 when it has nothing to show.
            format!(
                "{SHOWS_ALL}\n    {NETTOP}\n    has lsof && {{ tool lsof; {LSOF} 2>/dev/null; }}"
            ),
            format!("{LSOF}; [ $? -le 1 ]"),
        ),
        Question::Connections(port) => (
            format!("ss -tan 'sport = :{port}'"),
            ["-tanW", "-tan"].as_slice(),
            String::new(),
            // It cannot answer, see `is_port_unused`.
            ":".to_string(),
        ),
    };
    let linux: Vec<_> = (linux.iter())
        .map(|options| format!("{{ tool linux-netstat; netstat {options}; }}"))
        .collect();
    let linux = linux.join(" || ");
    format!(
        "\
echo fwd-scan-begin
PATH=\"$PATH:/usr/sbin:/sbin\"
LC_ALL=C
export PATH LC_ALL
has() {{ command -v \"$1\" >/dev/null 2>&1; }}
tool() {{ echo \"fwd-scan-tool $1\"; }}
end() {{ echo fwd-scan-end; exit; }}
bsd() {{ tool bsd-netstat; netstat \"$@\"; }}
system=$(uname -s 2>/dev/null)
case $system in
Darwin | *BSD | DragonFly)
  if has netstat; then
    case $system in
    Darwin) bsd -anl -p tcp || bsd -an -p tcp ;;
    OpenBSD | NetBSD) bsd -anv || bsd -an ;;
    *) bsd -anW || bsd -an ;;
    esac || exit
    {bsd_names}
    end
  fi ;;
*)
  if has ss; then
    tool ss
    {ss} && end
    exit
  fi
  if [ \"$system\" = Linux ] && has netstat; then
    {{ {linux}; }} && end
    exit
  fi ;;
esac
if has lsof; then
  tool lsof
  {lsof} && end
  exit
fi
echo fwd-scan-no-tool
"
    )
}

/// As fields for programs: the usual table cuts names after nine characters.
const LSOF: &str = "lsof -w -nP -iTCP -sTCP:LISTEN -FpcftnT";

/// The netstat of macOS 27 prints nothing when the program that asks is not from Apple, and this
/// one still shows every port (both tested on 27.3). One sample, with only the state of each.
const NETTOP: &str = "\
[ \"$system\" = Darwin ] && has nettop &&
      { tool nettop; nettop -L 1 -m tcp -n -x -J state 2>/dev/null; }";

/// FreeBSD can hide the sockets of other users and groups. Every other system prints nothing for
/// these names. It never applies to root, and an unknown user counts as not root.
const SHOWS_ALL: &str = "\
[ \"$(id -u 2>/dev/null)\" = 0 ] ||
      case $(sysctl -n security.bsd.see_other_uids security.bsd.see_other_gids 2>/dev/null) in
      *0*) echo fwd-scan-partial ;;
      esac";

/// What the tools printed, or why there is nothing.
pub fn answer(result: Result<Output, RunError>) -> Result<Vec<Part>, Scan> {
    let output = match result {
        Ok(output) => output,
        Err(RunError::CannotRun(e)) => return Err(failed(&e.to_string())),
        Err(RunError::TimedOut | RunError::TooMuchOutput) => return Err(failed("")),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut lines = stdout.lines().skip_while(|line| *line != "fwd-scan-begin");
    if lines.next().is_none() {
        // 255 is ssh itself: the connection failed, not the shell.
        return Err(match output.status.code() {
            Some(255) | None => failed(&stderr),
            _ => Scan::NoShell,
        });
    }
    let lines: Vec<&str> = lines.collect();
    match lines.split_last() {
        Some((&"fwd-scan-no-tool", _)) => Err(Scan::NoTool),
        Some((&"fwd-scan-end", lines)) => {
            let parts = parts(lines);
            match parts.is_empty() {
                true => Err(failed(&stderr)),
                false => Ok(parts),
            }
        }
        _ => Err(failed(&stderr)),
    }
}

fn parts(lines: &[&str]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for line in lines {
        if let Some(tool) = Tool::of_marker(line) {
            // The same one again: the attempt before it did not work.
            parts.retain(|part| part.tool != tool);
            parts.push(Part {
                tool,
                lines: vec![],
                is_partial: false,
            });
        } else if let Some(part) = parts.last_mut() {
            if *line == "fwd-scan-partial" {
                part.is_partial = true;
                continue;
            }
            part.lines.push(line.to_string());
        }
    }
    parts
}

pub fn failed(text: &str) -> Scan {
    Scan::Failed {
        ssh_text: ForeignText::new(text),
    }
}
