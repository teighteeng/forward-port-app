//! ssh command lines, config reader, login prompts.

use std::process::Command;

use crate::paths::Paths;

/// The one place an `ssh` command starts, so the config setting cannot be forgotten.
pub fn command(paths: &Paths) -> Command {
    let mut command = Command::new("ssh");
    if let Some(config) = &paths.ssh_config {
        command.arg("-F").arg(config);
    }
    command
}
