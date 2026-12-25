//! `cargo run --example write-fixtures`: the only thing that writes `tests/fixtures/`.
//! `cargo test` compares.

#[path = "mod.rs"]
mod fixtures;

fn main() -> std::io::Result<()> {
    let dir = fixtures::dir();
    std::fs::create_dir_all(&dir)?;
    let files = fixtures::files();
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".json") && !files.contains_key(&name) {
            println!("removed {name}");
            std::fs::remove_file(path)?;
        }
    }
    let mut written = 0;
    for (name, text) in &files {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_ref() != Some(text) {
            println!("wrote {name}");
            std::fs::write(path, text)?;
            written += 1;
        }
    }
    println!("{} files, {written} changed", files.len());
    Ok(())
}
