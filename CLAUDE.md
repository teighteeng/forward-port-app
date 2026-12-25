# Forward Port App

Plan, tasks and file ownership: `docs/structure-plan.md` (sections 8 and 9).

- Checks: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`.
- Never read or use the real `~/.ssh`. Every ssh call goes through `ssh::command`, and
  tests use `tests/rig` (`Rig::paths()`, `Rig::ssh()`).
- The command name is in two places: `name` in `Cargo.toml` (code reads `app::NAME`) and
  the file name `bin/fwd`. `tests/cli.rs` names the built binary too.
- No sync commands here: `sync-pull` replaces `.git` (plan, section 8).
- Commits: `type(scope): short title`, no body. No remote.
