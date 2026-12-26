# Forward Port App

Plan, tasks and file ownership: `docs/structure-plan.md` (sections 8 and 9).

- Layout: `cli/` (the Rust program, with the background process), `macos/` (the menu bar app), `fixtures/` (sample messages that both sides test against), `docs/`. Build output: `cli/target/` and `macos/target/`.
- Checks, run in `cli/`: `cargo test --no-fail-fast` (so a failing unit test does not hide the integration tests), `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`.
- Swift style is that of Xcode's own formatter with `macos/.swift-format`. Check, run in `macos/`: `xcrun swift-format lint --strict -r Sources Tests Package.swift` (`format -i` in place of `lint --strict` fixes it).
- Protocol messages live in `cli/src/proto/`; read the rules for change at the top of `mod.rs` first. After changing them, rewrite the sample files in `fixtures/` with `cargo run --example write-fixtures` (in `cli/`); `cargo test` only compares them. All integration tests are one program, `cli/tests/it/main.rs`.
- The Mac app has two builds of the same sources: `macos/fwd-install-app` (Swift package) and
  `macos/ForwardPort.xcodeproj` (its `xcode-add-fwd.sh` does the same packing). Change both together.
  A Claude session builds the app but never starts it: it uses the owner's real hosts.
- Never read or use the real `~/.ssh`. Every ssh call goes through `ssh::command`, and
  tests use `cli/tests/rig` (`Rig::paths()`, `Rig::ssh()`).
- The command name is in two places: `name` in `cli/Cargo.toml` (code reads `app::NAME`) and
  the file name `cli/fwd`. The Mac side names it in `DaemonPlace.swift` and `macos/mac-check.sh`. `cli/tests/it/cli.rs` names the built binary too.
- No sync commands here: `sync-pull` replaces `.git` (plan, section 8).
- Commits: `type(scope): short title`, no body. The remote is the owner's public GitHub repo (`origin`). Never commit to `main`: reviewed work is merged into the local branch `feat/next`, which goes to `main` through a pull request that the owner merges. Push only when the owner asks.
- From task 4 on, `fwd` without flags reads the owner's real `~/.ssh/config` and uses `~/.local/state/fwd`. A Claude session never runs it without both `--ssh-config` and `--state-dir`.
- Do not build or keep scratch files in `/tmp` beyond the short rig folders; it is small on this machine.
