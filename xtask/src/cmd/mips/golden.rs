//! Instruction-set reference model for the MIPS example (MIPS32 subset,
//! little-endian, branch delay slots).
//!
//!   golden run IMEM.hex [DMEM.hex]  run the images, print the MMIO output
//!                                   exactly like tb.sv (without the halt
//!                                   line); `golden: instret=N` on stderr
//!   golden expect NAME              expected output of progs/NAME.s,
//!                                   computed independently (cross-check)
//!
//! Memory model (must match mips_cpu.sv / tb.sv): imem IMEM_WORDS words,
//! indexed by pc[..:2] (mirrors); dmem DMEM_WORDS words, indexed by
//! addr[..:2] (mirrors). MMIO when addr[31:16] == 0xFFFF: +0 print int,
//! +4 print char, +8 halt, +0x10 UART byte, +0x14 UART status (reads 0).
//! div/divu by zero: quotient = all ones (negated if signs differ),
//! remainder = dividend (the RTL's restoring divider).

use std::io::Write;

const IMEM_WORDS: usize = 16384;
const DMEM_WORDS: usize = 16384;
const M: u64 = 0xFFFF_FFFF;
const M64: u128 = 0xFFFF_FFFF_FFFF_FFFF;

fn s32(x: u64) -> i64 {
    x as u32 as i32 as i64
}

/// the 16-bit immediate, sign-extended
fn simm(ins: u64) -> i64 {
    (ins & 0xFFFF) as i64 - ((ins & 0x8000) << 1) as i64
}

fn load_hex(path: Option<&str>, n: usize) -> Result<Vec<u64>, String> {
    let mut words: Vec<u64> = Vec::new();
    if let Some(path) = path {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        for ln in super::super::extlib::text::splitlines(&text) {
            let ln = ln.split("//").next().unwrap_or("").trim();
            if ln.is_empty() {
                continue;
            }
            if let Some(a) = ln.strip_prefix('@') {
                let addr = usize::from_str_radix(a, 16).map_err(|_| format!("{path}: bad address {ln}"))?;
                if addr > words.len() {
                    words.resize(addr, 0);
                }
                continue;
            }
            for t in ln.split_whitespace() {
                words.push(u64::from_str_radix(t, 16).map_err(|_| format!("{path}: bad word {t}"))?);
            }
        }
        if words.len() > n {
            return Err(format!("{path}: {} words > {n}", words.len()));
        }
    }
    words.resize(n, 0);
    Ok(words)
}

fn udiv(n: u64, d: u64) -> (u64, u64) {
    if d == 0 {
        (M, n)
    } else {
        (n / d, n % d)
    }
}

fn bit_length(x: u64) -> u64 {
    64 - x.leading_zeros() as u64
}

/// run the program; returns the retired instruction count
fn run(imem: &str, dmem: Option<&str>, max_steps: u64, w: &mut impl Write) -> Result<u64, String> {
    let imem = load_hex(Some(imem), IMEM_WORDS)?;
    let mut dmem = load_hex(dmem, DMEM_WORDS)?;
    let (im, dm) = (IMEM_WORDS as u64 - 1, DMEM_WORDS as u64 - 1);
    let mut r = [0u64; 32];
    let (mut hi, mut lo) = (0u64, 0u64);
    let (mut pc, mut npc) = (0u64, 4u64);
    let mut steps = 0u64;
    let io = |e: std::io::Error| e.to_string();
    while steps < max_steps {
        let ins = imem[((pc >> 2) & im) as usize];
        let cur = pc;
        pc = npc;
        npc = (npc + 4) & M;
        steps += 1;
        let op = ins >> 26;
        let rs = ((ins >> 21) & 31) as usize;
        let rt = ((ins >> 16) & 31) as usize;
        let a = r[rs];
        let b = r[rt];
        let mut dst = 0usize;
        let mut val = 0u64;
        if op == 0 {
            let f = ins & 63;
            let rd = ((ins >> 11) & 31) as usize;
            let sh = (ins >> 6) & 31;
            match f {
                0x20 | 0x21 => (dst, val) = (rd, (a + b) & M),
                0x22 | 0x23 => (dst, val) = (rd, a.wrapping_sub(b) & M),
                0x00 => (dst, val) = (rd, (b << sh) & M),
                0x02 => (dst, val) = (rd, b >> sh),
                0x03 => (dst, val) = (rd, (s32(b) >> sh) as u64 & M),
                0x04 => (dst, val) = (rd, (b << (a & 31)) & M),
                0x06 => (dst, val) = (rd, b >> (a & 31)),
                0x07 => (dst, val) = (rd, (s32(b) >> (a & 31)) as u64 & M),
                0x24 => (dst, val) = (rd, a & b),
                0x25 => (dst, val) = (rd, a | b),
                0x26 => (dst, val) = (rd, a ^ b),
                0x27 => (dst, val) = (rd, !(a | b) & M),
                0x2a => (dst, val) = (rd, (s32(a) < s32(b)) as u64),
                0x2b => (dst, val) = (rd, (a < b) as u64),
                0x08 => npc = a,
                0x09 => {
                    (dst, val) = (rd, (cur + 8) & M);
                    npc = a;
                }
                0x0a => {
                    if b == 0 {
                        (dst, val) = (rd, a)
                    }
                }
                0x0b => {
                    if b != 0 {
                        (dst, val) = (rd, a)
                    }
                }
                0x10 => (dst, val) = (rd, hi),
                0x12 => (dst, val) = (rd, lo),
                0x11 => hi = a,
                0x13 => lo = a,
                0x18 => {
                    let p = ((s32(a) * s32(b)) as u64) as u128 & M64;
                    (hi, lo) = ((p >> 32) as u64, p as u64 & M);
                }
                0x19 => {
                    let p = a * b;
                    (hi, lo) = (p >> 32, p & M);
                }
                0x1a => {
                    let (q, rm) = udiv(s32(a).unsigned_abs(), s32(b).unsigned_abs());
                    let (q, rm) = (q as i64, rm as i64);
                    lo = (if (a ^ b) & 0x8000_0000 != 0 { -q } else { q }) as u64 & M;
                    hi = (if a & 0x8000_0000 != 0 { -rm } else { rm }) as u64 & M;
                }
                0x1b => (lo, hi) = udiv(a, b),
                _ => return Err(format!("golden: unknown SPECIAL funct {f:#x} at pc {cur:#x} ({ins:08x})")),
            }
        } else if op == 0x09 || op == 0x08 {
            (dst, val) = (rt, (a as i64 + simm(ins)) as u64 & M);
        } else if matches!(op, 0x20 | 0x21 | 0x23 | 0x24 | 0x25) {
            let ad = (a as i64 + simm(ins)) as u64 & M;
            let word = if ad >> 16 == 0xFFFF { 0 } else { dmem[((ad >> 2) & dm) as usize] };
            let v = match op {
                0x23 => word,
                0x20 => (((word >> (8 * (ad & 3))) & 0xFF) as u8 as i8 as i64) as u64 & M,
                0x24 => (word >> (8 * (ad & 3))) & 0xFF,
                0x21 => (((word >> (16 * ((ad >> 1) & 1))) & 0xFFFF) as u16 as i16 as i64) as u64 & M,
                _ => (word >> (16 * ((ad >> 1) & 1))) & 0xFFFF,
            };
            (dst, val) = (rt, v);
        } else if matches!(op, 0x28 | 0x29 | 0x2b) {
            let ad = (a as i64 + simm(ins)) as u64 & M;
            if ad >> 16 == 0xFFFF {
                match (ad >> 2) & 7 {
                    0 => writeln!(w, "{}", s32(b)).map_err(io)?,
                    1 | 4 => {
                        // chr(b & 0xFF), written as UTF-8 like Python's stdout
                        let c = char::from_u32((b & 0xFF) as u32).unwrap();
                        let mut buf = [0; 4];
                        w.write_all(c.encode_utf8(&mut buf).as_bytes()).map_err(io)?;
                    }
                    // = RTL instret (the halt store itself does not retire)
                    2 => return Ok(steps - 1),
                    _ => {}
                }
            } else {
                let i = ((ad >> 2) & dm) as usize;
                if op == 0x2b {
                    dmem[i] = b;
                } else if op == 0x28 {
                    let s = 8 * (ad & 3);
                    dmem[i] = (dmem[i] & !(0xFF << s) & M) | ((b & 0xFF) << s);
                } else {
                    let s = 16 * ((ad >> 1) & 1);
                    dmem[i] = (dmem[i] & !(0xFFFF << s) & M) | ((b & 0xFFFF) << s);
                }
            }
        } else if op == 0x0f {
            (dst, val) = (rt, (ins & 0xFFFF) << 16);
        } else if op == 0x0d {
            (dst, val) = (rt, a | (ins & 0xFFFF));
        } else if op == 0x0c {
            (dst, val) = (rt, a & (ins & 0xFFFF));
        } else if op == 0x0e {
            (dst, val) = (rt, a ^ (ins & 0xFFFF));
        } else if op == 0x0a {
            (dst, val) = (rt, (s32(a) < simm(ins)) as u64);
        } else if op == 0x0b {
            (dst, val) = (rt, (a < (simm(ins) as u64 & M)) as u64);
        } else if matches!(op, 0x04 | 0x05 | 0x06 | 0x07 | 0x01) {
            let t = match op {
                0x04 => a == b,
                0x05 => a != b,
                0x06 => s32(a) <= 0,
                0x07 => s32(a) > 0,
                _ => {
                    if rt & 0x10 != 0 {
                        (dst, val) = (31, (cur + 8) & M);
                    }
                    if rt & 1 != 0 {
                        a >> 31 == 0
                    } else {
                        a >> 31 == 1
                    }
                }
            };
            if t {
                npc = (cur as i64 + 4 + (simm(ins) << 2)) as u64 & M;
            }
        } else if op == 0x02 {
            npc = ((cur + 4) & 0xF000_0000) | ((ins & 0x3FF_FFFF) << 2);
        } else if op == 0x03 {
            (dst, val) = (31, (cur + 8) & M);
            npc = ((cur + 4) & 0xF000_0000) | ((ins & 0x3FF_FFFF) << 2);
        } else if op == 0x1c {
            let f = ins & 63;
            let rd = ((ins >> 11) & 31) as usize;
            match f {
                0x02 => (dst, val) = (rd, (a * b) & M),
                0x00 | 0x01 | 0x04 | 0x05 => {
                    let p: i128 = if f == 0 || f == 4 { (s32(a) * s32(b)) as i128 } else { (a * b) as i128 };
                    let acc = ((hi as i128) << 32) | lo as i128;
                    let acc = (if f < 4 { acc + p } else { acc - p }) as u128 & M64;
                    (hi, lo) = ((acc >> 32) as u64, acc as u64 & M);
                }
                0x20 | 0x21 => {
                    let x = if f == 0x20 { a } else { !a & M };
                    (dst, val) = (rd, 32 - bit_length(x));
                }
                _ => return Err(format!("golden: unknown SPECIAL2 funct {f:#x} at pc {cur:#x}")),
            }
        } else {
            return Err(format!("golden: unknown opcode {op:#x} at pc {cur:#x} ({ins:08x})"));
        }
        if dst != 0 {
            r[dst] = val;
        }
    }
    w.write_all(b"timeout\n").map_err(io)?;
    Ok(steps)
}

fn fib(n: u64) -> u64 {
    if n < 2 {
        n
    } else {
        fib(n - 1) + fib(n - 2)
    }
}

/// outputs of the hand-written asm programs, computed independently of
/// any MIPS model
fn expected(name: &str) -> Option<String> {
    let lines = |v: &[i64]| v.iter().map(|x| format!("{x}\n")).collect::<String>();
    match name {
        "hello" => Some("Hi\n55\n-55\n".into()),
        "fib" => Some((0..21).map(|i| format!("{}\n", fib(i))).collect()),
        "sort" => {
            let mut s: u64 = 12345;
            let mut a = Vec::new();
            for _ in 0..200 {
                s = (s.wrapping_mul(1103515245) + 12345) & M;
                a.push((s >> 8) & 0xFFFF);
            }
            a.sort();
            let sum: u64 = a.iter().enumerate().map(|(i, v)| v * (i as u64 + 1)).sum();
            let chk = s32(sum & M);
            Some(format!("{chk}\n1\n{}\n{}\n", a[0], a[199]))
        }
        "sieve" => {
            let mut fl = vec![true; 3000];
            fl[0] = false;
            fl[1] = false;
            for i in 2..3000 {
                if i * i >= 3000 {
                    break;
                }
                if fl[i] {
                    for j in (i * i..3000).step_by(i) {
                        fl[j] = false;
                    }
                }
            }
            let ps: Vec<usize> = (0..3000).filter(|&i| fl[i]).collect();
            Some(format!("{}\n{}\n", ps.len(), ps[ps.len() - 1]))
        }
        // hand-checked values (see the comments in progs/isa.s); 604 / 668
        // are link addresses
        "isa" => Some(lines(&[
            -69, 170, -30567, 43707, 295248435, 51, -16384, 268435392, -64, 1023, -64513, 1, 0, 1, 305397760, 77,
            77, 36, 25, 32, 22, -21, -1, 1, 0, 2, -2, -1, 1431655763, 0, -2147483648, -1, 3, 135, -18, -8, -27, -6,
            2147483621, -27, 37, 604, 1000, 42, 668, 7, 295248436,
        ])),
        _ => None,
    }
}

const USAGE: &str = "\
usage: cargo xtask mips golden run IMEM.hex [DMEM.hex]
       cargo xtask mips golden expect NAME
";

pub fn main(args: &[String]) -> Result<i32, String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["run", imem, rest @ ..] if rest.len() <= 1 => {
            let stdout = std::io::stdout();
            let mut w = std::io::BufWriter::new(stdout.lock());
            let r = run(imem, rest.first().copied(), 500_000_000, &mut w);
            w.flush().map_err(|e| e.to_string())?;
            let n = r?;
            eprintln!("golden: instret={n}");
            Ok(0)
        }
        ["expect", name] => match expected(name) {
            Some(e) => {
                print!("{e}");
                Ok(0)
            }
            None => Ok(1),
        },
        _ => {
            eprint!("{USAGE}");
            Ok(2)
        }
    }
}
