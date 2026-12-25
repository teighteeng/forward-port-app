//! `--self-check`: is this machine ready. It never reads the SSH config.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use crate::paths::Paths;

/// ssh adds 17 characters while it creates a control socket (tested on Linux). macOS
/// paths hold 4 bytes less.
const SOCKET_LIMIT: usize = if cfg!(target_os = "macos") { 86 } else { 90 };

pub fn run(paths: &Paths) -> ExitCode {
    let rows = [
        ("ssh", ssh()),
        ("state folder", state_folder(&paths.state_dir)),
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

/// Creates the folder, readable by the user only, and proves a file can be written.
fn state_folder(dir: &Path) -> Result<String, String> {
    let shown = dir.display();
    let fail = |e: io::Error| format!("{shown}: {e}");
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(fail(e)),
        _ => {}
    }
    let mode = fs::metadata(dir).map_err(fail)?.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(format!("{shown}: others can read it, run chmod 700 on it"));
    }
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
