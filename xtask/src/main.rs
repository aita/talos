//! Developer tasks for Talos, run with `cargo xtask COMMAND ...` (an alias
//! defined in `.cargo/config.toml`). Standard library only.
//!
//! Each command lives in its own module below `cmd/` and exposes
//! `pub fn main(args: &[String]) -> i32` (the process exit status).

mod cmd;
mod json;
mod util;

const USAGE: &str = "\
usage: cargo xtask COMMAND [ARGS...]

commands:
  regress [quick|full|ext|all] [OPTIONS]   run the regression suites
                                            (cargo xtask regress --help)
  help                                      show this message
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("regress") => cmd::regress::main(&args[1..]),
        Some("help" | "-h" | "--help") => {
            print!("{USAGE}");
            0
        }
        None => {
            eprint!("{USAGE}");
            2
        }
        Some(other) => {
            eprintln!("xtask: unknown command '{other}'");
            eprint!("{USAGE}");
            2
        }
    };
    std::process::exit(code);
}
