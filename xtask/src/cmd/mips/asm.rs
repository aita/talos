//! A tiny MIPS32 assembler for the MIPS example. Real MIPS semantics: every
//! branch / jump has a delay slot, and the assembler does NOT fill it (no
//! .set reorder): the instruction written after a branch always executes.
//! Put a nop there if needed. Multi-word pseudo-instructions (li, la, blt,
//! bge) must not be placed in a delay slot.

use std::collections::HashMap;

const REGS: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "s0", "s1", "s2",
    "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp", "ra",
];

fn lookup<T: Copy>(t: &[(&str, T)], k: &str) -> Option<T> {
    t.iter().find(|e| e.0 == k).map(|e| e.1)
}

/// SPECIAL rd, rs, rt
const R3: [(&str, u32); 12] = [
    ("add", 0x20),
    ("addu", 0x21),
    ("sub", 0x22),
    ("subu", 0x23),
    ("and", 0x24),
    ("or", 0x25),
    ("xor", 0x26),
    ("nor", 0x27),
    ("slt", 0x2a),
    ("sltu", 0x2b),
    ("movz", 0x0a),
    ("movn", 0x0b),
];
/// rd, rt, shamt
const SHIFT: [(&str, u32); 3] = [("sll", 0), ("srl", 2), ("sra", 3)];
/// rd, rt, rs
const SHIFTV: [(&str, u32); 3] = [("sllv", 4), ("srlv", 6), ("srav", 7)];
/// rs, rt
const HILO2: [(&str, u32); 4] = [("mult", 0x18), ("multu", 0x19), ("div", 0x1a), ("divu", 0x1b)];
/// SPECIAL2 rs, rt
const MAC: [(&str, u32); 4] = [("madd", 0), ("maddu", 1), ("msub", 4), ("msubu", 5)];
const IMM: [(&str, u32); 7] = [
    ("addi", 8),
    ("addiu", 9),
    ("slti", 10),
    ("sltiu", 11),
    ("andi", 12),
    ("ori", 13),
    ("xori", 14),
];
const MEM: [(&str, u32); 8] = [
    ("lb", 0x20),
    ("lh", 0x21),
    ("lw", 0x23),
    ("lbu", 0x24),
    ("lhu", 0x25),
    ("sb", 0x28),
    ("sh", 0x29),
    ("sw", 0x2b),
];
const BR2: [(&str, u32); 2] = [("beq", 4), ("bne", 5)];
const BR1: [(&str, (u32, u32)); 6] = [
    ("blez", (6, 0)),
    ("bgtz", (7, 0)),
    ("bltz", (1, 0)),
    ("bgez", (1, 1)),
    ("bltzal", (1, 16)),
    ("bgezal", (1, 17)),
];

fn reg(s: &str) -> Result<u32, String> {
    let s = s.trim().trim_start_matches('$');
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        return s.parse().map_err(|_| format!("bad register {s}"));
    }
    REGS.iter().position(|r| *r == s).map(|i| i as u32).ok_or_else(|| format!("unknown register {s}"))
}

/// pseudo-instructions -> list of (op, args)
fn expand(op: &str, a: &[String]) -> Vec<(String, Vec<String>)> {
    let v = |op: &str, args: &[&str]| (op.to_string(), args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let at = |i: usize| a.get(i).copied().unwrap_or("");
    match op {
        "nop" => vec![v("sll", &["$zero", "$zero", "0"])],
        "move" => vec![v("addu", &[at(0), at(1), "$zero"])],
        "b" => vec![v("beq", &["$zero", "$zero", at(0)])],
        "bal" => vec![v("bgezal", &["$zero", at(0)])],
        "beqz" => vec![v("beq", &[at(0), "$zero", at(1)])],
        "bnez" => vec![v("bne", &[at(0), "$zero", at(1)])],
        "neg" => vec![v("subu", &[at(0), "$zero", at(1)])],
        "not" => vec![v("nor", &[at(0), at(1), "$zero"])],
        "li" | "la" => vec![
            v("lui", &[at(0), &format!("%hi({})", at(1))]),
            v("ori", &[at(0), at(0), &format!("%lo({})", at(1))]),
        ],
        "blt" => vec![v("slt", &["$at", at(0), at(1)]), v("bne", &["$at", "$zero", at(2)])],
        "bge" => vec![v("slt", &["$at", at(0), at(1)]), v("beq", &["$at", "$zero", at(2)])],
        "jalr" if a.len() == 1 => vec![v("jalr", &["$ra", at(0)])],
        _ => vec![v(op, &a)],
    }
}

enum Line {
    Label(String),
    Ins(String, Vec<String>),
}

pub fn assemble(src: &str) -> Result<Vec<u32>, String> {
    let mut lines = Vec::new();
    for ln in super::super::extlib::text::splitlines(src) {
        let mut ln = ln.split('#').next().unwrap_or("").trim().to_string();
        while let Some((lab, rest)) = ln.split_once(':') {
            lines.push(Line::Label(lab.trim().to_string()));
            ln = rest.trim().to_string();
        }
        if ln.is_empty() {
            continue;
        }
        let (op, rest) = match ln.split_once(char::is_whitespace) {
            Some((o, r)) => (o, Some(r.trim())),
            None => (ln.as_str(), None),
        };
        let args: Vec<String> = match rest {
            Some(r) if !r.is_empty() => r.split(',').map(|x| x.trim().to_string()).collect(),
            _ => Vec::new(),
        };
        for (o, a) in expand(op, &args) {
            lines.push(Line::Ins(o, a));
        }
    }
    let mut labels: HashMap<String, i64> = HashMap::new();
    let mut pc: i64 = 0;
    for l in &lines {
        match l {
            Line::Label(n) => {
                labels.insert(n.clone(), pc);
            }
            Line::Ins(..) => pc += 4,
        }
    }
    let num = |s: &str| -> Result<i64, String> {
        let s = s.trim();
        if let Some(v) = labels.get(s) {
            return Ok(*v);
        }
        super::py_int(s).ok_or_else(|| format!("invalid literal for int() with base 0: '{s}'"))
    };
    let val = |s: &str| -> Result<i64, String> {
        for (p, hi) in [("%hi(", true), ("%lo(", false)] {
            if let Some(inner) = s.strip_prefix(p).and_then(|r| r.strip_suffix(')')) {
                let v = num(inner)? & 0xFFFF_FFFF;
                return Ok(if hi { v >> 16 } else { v & 0xFFFF });
            }
        }
        num(s)
    };
    let mut words = Vec::new();
    pc = 0;
    for l in &lines {
        let Line::Ins(op, a) = l else { continue };
        let op = op.as_str();
        let arg = |i: usize| -> Result<&str, String> {
            a.get(i).map(String::as_str).ok_or_else(|| format!("{op}: missing operand {}", i + 1))
        };
        let r = |i: usize| -> Result<u32, String> { reg(arg(i)?) };
        let boff = |s: &str| -> Result<u32, String> { Ok((((val(s)? - (pc + 4)) >> 2) & 0xFFFF) as u32) };
        let w: u32 = if let Some(f) = lookup(&R3, op) {
            (r(1)? << 21) | (r(2)? << 16) | (r(0)? << 11) | f
        } else if let Some(f) = lookup(&SHIFT, op) {
            (r(1)? << 16) | (r(0)? << 11) | (((val(arg(2)?)? & 31) as u32) << 6) | f
        } else if let Some(f) = lookup(&SHIFTV, op) {
            (r(2)? << 21) | (r(1)? << 16) | (r(0)? << 11) | f
        } else if let Some(f) = lookup(&HILO2, op) {
            (r(0)? << 21) | (r(1)? << 16) | f
        } else if op == "mfhi" || op == "mflo" {
            (r(0)? << 11) | if op == "mfhi" { 0x10 } else { 0x12 }
        } else if op == "mthi" || op == "mtlo" {
            (r(0)? << 21) | if op == "mthi" { 0x11 } else { 0x13 }
        } else if op == "jr" {
            (r(0)? << 21) | 8
        } else if op == "jalr" {
            (r(1)? << 21) | (r(0)? << 11) | 9
        } else if op == "mul" {
            (0x1c << 26) | (r(1)? << 21) | (r(2)? << 16) | (r(0)? << 11) | 2
        } else if op == "clz" || op == "clo" {
            (0x1c << 26) | (r(1)? << 21) | (r(0)? << 16) | (r(0)? << 11) | if op == "clz" { 0x20 } else { 0x21 }
        } else if let Some(f) = lookup(&MAC, op) {
            (0x1c << 26) | (r(0)? << 21) | (r(1)? << 16) | f
        } else if let Some(o) = lookup(&MEM, op) {
            // (.*)\((.*)\): the last '(' of an operand ending in ')'
            let m = arg(1)?;
            let (off, base) = m
                .strip_suffix(')')
                .and_then(|x| x.rsplit_once('('))
                .ok_or_else(|| format!("{op}: bad memory operand {m}"))?;
            let off = if off.trim().is_empty() { 0 } else { val(off)? };
            (o << 26) | (reg(base)? << 21) | (r(0)? << 16) | (off & 0xFFFF) as u32
        } else if let Some(o) = lookup(&BR2, op) {
            (o << 26) | (r(0)? << 21) | (r(1)? << 16) | boff(arg(2)?)?
        } else if let Some((o, rt)) = lookup(&BR1, op) {
            (o << 26) | (r(0)? << 21) | (rt << 16) | boff(arg(1)?)?
        } else if op == "lui" {
            (15 << 26) | (r(0)? << 16) | (val(arg(1)?)? & 0xFFFF) as u32
        } else if let Some(o) = lookup(&IMM, op) {
            (o << 26) | (r(1)? << 21) | (r(0)? << 16) | (val(arg(2)?)? & 0xFFFF) as u32
        } else if op == "j" || op == "jal" {
            ((if op == "j" { 2 } else { 3 }) << 26) | ((val(arg(0)?)? >> 2) & 0x3FF_FFFF) as u32
        } else if op == ".word" {
            (val(arg(0)?)? & 0xFFFF_FFFF) as u32
        } else {
            return Err(format!("unknown op {op}"));
        };
        words.push(w);
        pc += 4;
    }
    Ok(words)
}

pub fn main(args: &[String]) -> Result<i32, String> {
    let [src, out] = args else {
        return Err("usage: cargo xtask mips asm PROG.s OUT.hex".into());
    };
    let text = std::fs::read_to_string(src).map_err(|e| format!("{src}: {e}"))?;
    let ws = assemble(&text).map_err(|e| format!("{src}: {e}"))?;
    let hex: Vec<String> = ws.iter().map(|w| format!("{w:08x}")).collect();
    std::fs::write(out, hex.join("\n") + "\n").map_err(|e| format!("{out}: {e}"))?;
    eprintln!("{src}: {} words", ws.len());
    Ok(0)
}
