//! `cli/fwd`, which builds the program and runs it. Here it has a tiny program next to it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder(PathBuf);

impl Folder {
    /// Not in the rig's one, which is on a small disk.
    fn new() -> Self {
        let name = format!("script-{}", std::process::id());
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn may_run(&self, name: &str) {
        fs::set_permissions(self.0.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A project of somebody else can hold settings for cargo that run its own programs.
#[test]
fn the_folder_it_is_called_from_has_no_say_in_the_build() {
    let folder = Folder::new();
    let ours = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/fwd")).unwrap();
    folder.write("cli/fwd", &ours);
    folder.may_run("cli/fwd");
    let package = "[package]\nname = \"fwd\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    folder.write("cli/Cargo.toml", &format!("{package}\n[workspace]\n"));
    let lock = "version = 4\n\n[[package]]\nname = \"fwd\"\nversion = \"0.1.0\"\n";
    folder.write("cli/Cargo.lock", lock);
    let main = "fn main() { println!(\"{}\", std::env::current_dir().unwrap().display()); }";
    folder.write("cli/src/main.rs", main);

    let config = "[build]\nrustc-wrapper = \"./wrap.sh\"\n";
    folder.write("theirs/.cargo/config.toml", config);
    folder.write("theirs/wrap.sh", "#!/bin/sh\n: >ran\nexec \"$@\"\n");
    folder.may_run("theirs/wrap.sh");
    // rustup would look for this one.
    folder.write(
        "theirs/rust-toolchain.toml",
        "[toolchain]\nchannel = \"no-such-one\"\n",
    );

    let theirs = folder.0.join("theirs");
    let output = Command::new(folder.0.join("cli/fwd"))
        .current_dir(&theirs)
        // The cargo that runs this test sets some that a shell does not have.
        .env_remove("RUSTUP_TOOLCHAIN")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!theirs.join("ran").exists(), "their program ran: {said}");
    assert!(output.status.success(), "{said}");
    // The program itself still runs where it was called.
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(Path::new(text.trim()), theirs);
}
