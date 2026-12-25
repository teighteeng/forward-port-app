# Forward Port App

Plan, tasks and file ownership: `docs/structure-plan.md` (sections 8 and 9).

- Checks: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`.
- Protocol messages live in `src/proto/`; read the rules for change at the top of `mod.rs` first. After changing them, rewrite the sample files with `cargo run --example write-fixtures`; `cargo test` only compares them. All integration tests are one program, `tests/it/main.rs`.
- Never read or use the real `~/.ssh`. Every ssh call goes through `ssh::command`, and
  tests use `tests/rig` (`Rig::paths()`, `Rig::ssh()`).
- The command name is in two places: `name` in `Cargo.toml` (code reads `app::NAME`) and
  the file name `bin/fwd`. The Mac side names it in `DaemonPlace.swift` and `macos/mac-check.sh`. `tests/it/cli.rs` names the built binary too.
- No sync commands here: `sync-pull` replaces `.git` (plan, section 8).
- Commits: `type(scope): short title`, no body. No remote.
- From task 4 on, `fwd` without flags reads the owner's real `~/.ssh/config` and uses `~/.local/state/fwd`. A Claude session never runs it without both `--ssh-config` and `--state-dir`.
- Do not build or keep scratch files in `/tmp` beyond the short rig folders; it is small on this machine.
