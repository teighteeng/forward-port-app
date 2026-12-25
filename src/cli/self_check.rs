//! `--self-check`: is this machine ready. It never reads the SSH config.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use crate::paths::Paths;

/// ssh adds 17 characters while it creates a control socket (tested on Linux). macOS
/// paths hold 4 bytes less.
const SOCKET_LIMIT: usize = if cfg!(target_os = "macos") { 86 } else { 90 };

pub fn run(paths: &Paths) -> ExitCode {
    let rows = [
        ("ssh", ssh()),
        ("state folder", state_folder(paths)),
        ("socket path", socket_path(&paths.state_dir)),
    ];
    for (name, result) in &rows {
        match result {
            Ok(detail) => println!("✓ {name:<13} {detail}"),
            Err(problem) => println!("✗ {name:<13} {problem}"),
        }
    }
    if rows.iter().all(|row| row.1.is_ok()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn ssh() -> Result<String, String> {
    let output = Command::new("ssh")
        .arg("-V")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run ssh: {e}"))?;
    if !output.status.success() {
        return Err("`ssh -V` failed".into());
    }
    Ok(String::from_utf8_lossy(&output.stderr).trim().to_string())
}

/// Proves a file can be written.
fn state_folder(paths: &Paths) -> Result<String, String> {
    paths.make_state_dir()?;
    let dir = &paths.state_dir;
    let shown = dir.display();
    let fail = |e: io::Error| format!("{shown}: {e}");
    let probe = dir.join(format!(".self-check.{}", std::process::id()));
    fs::write(&probe, "").map_err(fail)?;
    fs::remove_file(&probe).map_err(fail)?;
    Ok(shown.to_string())
}

/// A control socket is `<state folder>/s/<10 characters>`.
fn socket_path(dir: &Path) -> Result<String, String> {
    let length = dir.as_os_str().len() + "/s/".len() + 10;
    if length <= SOCKET_LIMIT {
        Ok(format!("{length} of {SOCKET_LIMIT} bytes"))
    } else {
        Err(format!(
            "{length} bytes, the limit is {SOCKET_LIMIT}: the home folder path is too long"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_path_limit() {
        let longest = "a".repeat(SOCKET_LIMIT - 13);
        assert!(socket_path(Path::new(&longest)).is_ok());
        assert!(socket_path(Path::new(&format!("{longest}a"))).is_err());
    }
}
