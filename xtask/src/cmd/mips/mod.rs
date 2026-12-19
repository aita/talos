//! `cargo xtask mips ...`: the tools of the MIPS example (examples/mips):
//!
//!   mips asm PROG.s OUT.hex            assembler (asm.rs)
//!   mips golden run IMEM.hex [DMEM.hex] ISA reference model (golden.rs)
//!   mips golden expect NAME            independent expected output of progs/NAME.s
//!   mips mkhex PROG.elf IMEM.hex DMEM.hex  ELF -> $readmemh images (mkhex.rs)

mod asm;
mod golden;
mod mkhex;

const USAGE: &str = "\
usage: cargo xtask mips asm PROG.s OUT.hex
       cargo xtask mips golden run IMEM.hex [DMEM.hex]
       cargo xtask mips golden expect NAME
       cargo xtask mips mkhex PROG.elf IMEM.hex DMEM.hex
";

pub fn main(args: &[String]) -> i32 {
    let r = match args.first().map(String::as_str) {
        Some("asm") => asm::main(&args[1..]),
        Some("golden") => golden::main(&args[1..]),
        Some("mkhex") => mkhex::main(&args[1..]),
        Some("-h" | "--help" | "help") => {
            print!("{USAGE}");
            return 0;
        }
        _ => {
            eprint!("{USAGE}");
            return 2;
        }
    };
    match r {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// Python's int(s, 0): optional sign, 0x / 0o / 0b prefixes, decimal
/// without leading zeros, `_` between digits
pub fn py_int(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let lower = s.to_ascii_lowercase();
    let (radix, digits) = if let Some(d) = lower.strip_prefix("0x") {
        (16, d.strip_prefix('_').unwrap_or(d))
    } else if let Some(d) = lower.strip_prefix("0o") {
        (8, d.strip_prefix('_').unwrap_or(d))
    } else if let Some(d) = lower.strip_prefix("0b") {
        (2, d.strip_prefix('_').unwrap_or(d))
    } else {
        (10, lower.as_str())
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let clean: String = digits.chars().filter(|&c| c != '_').collect();
    if radix == 10 && clean.len() > 1 && clean.starts_with('0') && clean.chars().any(|c| c != '0') {
        return None;
    }
    let v = i64::from_str_radix(&clean, radix).ok()?;
    Some(if neg { -v } else { v })
}

#[cfg(test)]
mod tests {
    use super::py_int;

    #[test]
    fn int0() {
        assert_eq!(py_int(" 42 "), Some(42));
        assert_eq!(py_int("-0x10"), Some(-16));
        assert_eq!(py_int("0b101"), Some(5));
        assert_eq!(py_int("1_000"), Some(1000));
        assert_eq!(py_int("010"), None);
        assert_eq!(py_int("00"), Some(0));
        assert_eq!(py_int("x"), None);
    }
}
