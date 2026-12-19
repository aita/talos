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
  sv-tests [DIR] [OPTIONS]                  run sv-tests, write a CSV
                                            (cargo xtask sv-tests --help)
  ivtest [DIR] [OPTIONS]                    run ivtest, write a CSV
                                            (cargo xtask ivtest --help)
  vcd-cmp A.vcd B.vcd                       compare the value changes of
                                            two VCD files
  mips asm|golden|mkhex ...                 the MIPS example's assembler,
                                            ISA model and ELF converter
  fuzz-jit [N_SEEDS] [FIRST_SEED] [OPTIONS] fuzz the JIT against the
                                            interpreter
  fuzz-ref [N_SEEDS] [FIRST_SEED] [OPTIONS] fuzz talos against iverilog
  help                                      show this message
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("regress") => cmd::regress::main(&args[1..]),
        Some("sv-tests") => cmd::sv_tests::main(&args[1..]),
        Some("ivtest") => cmd::ivtest::main(&args[1..]),
        Some("vcd-cmp") => cmd::vcd_cmp::main(&args[1..]),
        Some("mips") => cmd::mips::main(&args[1..]),
        Some("fuzz-jit") => cmd::fuzz::jit::main(&args[1..]),
        Some("fuzz-ref") => cmd::fuzz::reference::main(&args[1..]),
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
