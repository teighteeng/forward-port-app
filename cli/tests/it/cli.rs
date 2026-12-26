use std::process::{Command, Output, Stdio};

use app::proto::Outcome;
use app::proto::reply::Error;

use crate::rig::StateDir;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fwd"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run the program")
}

#[test]
fn help() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("usage: "));
}

const COMMANDS: [&str; 10] = [
    "status", "scan", "forward", "expose", "stop", "saved", "save", "start", "forget", "settings",
];

#[test]
fn every_command_has_its_own_help() {
    let all = String::from_utf8(run(&["--help"]).stdout).unwrap();
    for command in COMMANDS {
        for args in [&[command, "--help"][..], &[command, "x", "-h"]] {
            let output = run(args);
            assert_eq!(output.status.code(), Some(0));
            let text = String::from_utf8(output.stdout).unwrap();
            let first = format!("usage: fwd {command} [--json]\n\n  {command} ");
            assert!(text.starts_with(&first), "{text}");
            assert!(text.contains("--json  ") && text.contains("exit 0 ok, 1 error, 2 wrong"));
            let is_public = ["expose", "start"].contains(&command);
            assert_eq!(text.contains("--anyone --yes"), is_public, "{text}");
            // Not one line that the whole help does not have.
            for line in text.lines().skip(1) {
                assert!(all.contains(line), "{line}");
            }
        }
    }
    for line in all.lines() {
        assert!(line.chars().count() <= 100, "{line}");
    }
}

/// Words for a person go to stderr, and with --json one object says the same to a script.
#[test]
fn an_error_says_what_to_do_next() {
    let home = StateDir::new();
    let errors = [
        (&["scan", "nobody"][..], "SSH config", Error::NotFound),
        (&["forward", "nobody", "80"], "SSH config", Error::NotFound),
        (&["expose", "nobody", "80"], "SSH config", Error::NotFound),
        (&["stop", "80"], "fwd status", Error::NotFound),
        (&["save", "80"], "fwd status", Error::NotFound),
        (&["start", "80"], "fwd status", Error::NotFound),
        (&["forget", "80"], "fwd status", Error::NotFound),
    ];
    for (args, next, wanted) in errors {
        let output = home.fwd(args).stderr(Stdio::piped()).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let words = String::from_utf8(output.stderr).unwrap();
        assert!(
            words.starts_with("fwd: ") && words.contains(next),
            "{words}"
        );

        let args = [args, &["--json"]].concat();
        let output = home.fwd(&args).stderr(Stdio::piped()).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(output.stderr, words.as_bytes());
        let Ok(Outcome::Failed { error, .. }) = serde_json::from_slice(&output.stdout) else {
            panic!("{args:?}: {output:?}");
        };
        assert_eq!(error, wanted);
    }
}

#[test]
fn wrong_words_show_the_help_of_their_command() {
    let home = StateDir::new();
    let output = home
        .fwd(&["forward", "rig"])
        .stderr(Stdio::piped())
        .output();
    let output = output.unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(
        text.contains("usage: fwd forward") && !text.contains("scan-every"),
        "{text}"
    );
}

#[test]
fn wrong_usage_is_exit_2() {
    assert_eq!(run(&["--nope"]).status.code(), Some(2));
    assert_eq!(run(&["--state-dir"]).status.code(), Some(2));
}

#[test]
fn self_check_uses_the_given_state_folder() {
    let dir = std::path::PathBuf::from(format!("/tmp/fwd-cli-test.{}", std::process::id()));
    let output = run(&["--self-check", "--state-dir", dir.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let made = dir.is_dir();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(output.status.success(), "{text}");
    assert!(made);
}
