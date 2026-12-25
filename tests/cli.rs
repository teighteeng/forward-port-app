use std::process::{Command, Output, Stdio};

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
