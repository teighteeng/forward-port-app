use std::process::ExitCode;

fn main() -> ExitCode {
    // Now, because a rebuild while this runs would change it.
    let _ = app::program();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    app::askpass::run(&args).unwrap_or_else(|| app::cli::run(args))
}
