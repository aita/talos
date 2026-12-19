//! `cargo xtask fuzz-ref`: differential fuzzing against an independent
//! simulator. Random Verilog-2005 designs (plus simple SystemVerilog that
//! iverilog -g2012 accepts) run in iverilog and in Talos (interpreter,
//! --jit, and --jit --two-state for designs that never observe x or z);
//! the outputs must be equal.
//!
//! Designs are deterministic and race-free: expression checks run in a
//! single process, or (process designs) in clocked processes, always @*
//! blocks and continuous assignments that the JIT compiles, read once per
//! cycle after the inputs settle; nets change only at multiples of 10 and
//! are sampled at offsets the delays cannot reach; clocked processes
//! communicate only through nonblocking assignments. Each seed gives a 4-state design (run
//! with --no-jit and --jit) and a 2-state one (`SEEDt`, run with
//! --jit --two-state and --no-jit). Output lines carry a tag (E12, N3, ...)
//! that names the statement that printed them.
//!
//! iverilog runs with -gstrict-expr-width: by default it widens unsized
//! expressions so they do not lose bits, which IEEE 1364/1800 does not.
//!
//! Patterns excluded on purpose (iverilog deviates from IEEE 1364/1800
//! there, Talos follows the standard; ref_gen.rs avoids them where noted):
//!   - $itor of an operand wider than 32 bits or of an unsigned 32-bit one
//!     (iverilog converts it to integer first)
//!   - reals assigned to variables of more than 64 bits (iverilog turns
//!     -0.001 into -2**64 in 65 bits)
//!   - unsized decimal literals of 2**31 or more (iverilog widens them)
//!   - negative exponents of a base wider than 32 bits (iverilog gives 0,
//!     not x or 1 as IEEE 1800-2017 table 11-4 says)
//!   - $rtoi of a value out of the integer range (undefined)
//!   - real formats of $rtoi (iverilog prints the integer as unsigned)
//!   - out-of-range +:/-: selects of 1-bit vectors (the direction of [n:n]
//!     is not defined; iverilog itself is not consistent)
//!   - real formats of signed integral arguments (iverilog often drops the
//!     sign: $display("%f", $signed(u)) shows 254.0 for u = 8'hfe)
//!   - 1-bit signed vectors (iverilog's %d field width of x is 1, not 2)
//!   - unsized signed based literals (iverilog sign-extends 'sh8 to -8)
//!   - signed values with x or z bits converted to real (iverilog gives
//!     nonsense such as -0.0)
//!   - constant out-of-range memory indices (iverilog folds m[9] to an
//!     unsized 'bx that fills the whole context)
//!   - $signed of a parameter (iverilog keeps it unsigned)
//!   - integers of more than 53 bits in real arithmetic (iverilog rounds
//!     them inexactly)
//!   - ?: of reals with an x condition (IEEE 1364-2005 5.1.13 says 0.0;
//!     iverilog gives the operand when both are equal)
//!   - part-selects of signed memory words (iverilog keeps them signed)
//!   - memory and bit-select indices wider than 32 bits (iverilog drops the
//!     high bits)
//!   - signed variable indices of memories whose low bound is not 0
//!     (iverilog subtracts the bound in the width of the index: a 4-bit
//!     index of -8 reads m[8] of m[3:8], not x)
//!   - drivers with strength whose value is truncated to the net (iverilog
//!     resolves (weak1, strong0) 16'hffff on a 2-bit tri against strong 0
//!     as StX); they are cast to the net width
//!   - rise/fall/turn-off delays of vector nets (for a new value with some
//!     x or z bits IEEE 1364-2005 6.1.3 says rise, iverilog takes the
//!     longest delay of the bits; Talos follows the LRM,
//!     tests/e2/vec_net_delay_xz.sv)
//!   - memories with a negative bound read with an unsigned variable index
//!     (iverilog wraps m[14] of m[-2:3] to m[-2])
//!   - $signed / $unsigned in drivers of nets with several drivers
//!     (iverilog resolves wor n = $unsigned(i) with a delayed driver
//!     wrongly)
//!   - drive strengths on nets with three drivers (a pullup or the pull of
//!     a tri0/tri1 net counts): iverilog combines them in order, so
//!     (pull1, pull0) 0 + (weak1, strong0) x + pullup gives St0..Pu0 = 0;
//!     combined in any order (IEEE 1364-2005 7.11) Pu0 and Pu1 make the
//!     result range St0..Pu1 = x, which Talos gives
//!   - -: selects of ascending vectors (iverilog reads v[8 -: 3] of v[8:10]
//!     as 000, not v[6:8] = xx0)
//!   - %t of integer times that $timeformat shows with fewer digits than
//!     they have (iverilog truncates 155ps to 0.1 ns, Talos rounds to
//!     0.2 ns); $timeformat uses ps or fs
//!   - ?: with an unknown condition and z in the same bit of both operands
//!     (iverilog gives z, IEEE 1364-2005 table 5-21 says x): drivers of
//!     tri-state nets use known conditions, the second operand of other
//!     ?: is ~(~b), which has no z bits
//!   - ?: with a constant condition: iverilog folds it to the selected
//!     operand, which keeps its own width and signedness instead of those
//!     of both operands (IEEE 1364-2005 5.5.1): (1 ? $rtoi(-2.5) : u[0])
//!     prints -2, not 4294967294; (0 ? 1.5 : w) + m gives -1 for w = 0,
//!     m = 5. Conditions read a variable
//!   - left shifts feeding arithmetic in an assignment to a narrower
//!     target: iverilog evaluates the shift in the target width, so
//!     v5 = (u << 16) + 0 with u = 8'bx and a 16-bit v5 gives 0, not x
//!     (the sum is 32 bits wide and has x operand bits, IEEE 1364-2005
//!     5.4.1, 5.1.5). Such shifts are made self-determined ({u << 16})
//!     in 4-state designs
//!   - -: selects with a constant base as wide as the vector, partly out
//!     of range (iverilog reads x3[4 -: 3] of reg [2:0] x3 as x3, not
//!     {xx, x3[2]})
//!   - part-selects of all the bits of a signed vector in shift amounts
//!     (iverilog reads s[2:0] as signed there: 8'd1 << s[2:0] with
//!     s = 3'sb101 gives 0, not 32)
//!   - $signed / $unsigned of a whole delayed continuous assignment
//!     (iverilog drops the delay of assign #1 n = $signed(i))
//!   - delayed drivers whose inputs change at different times: iverilog
//!     re-schedules a pending update whenever an input changes, even if
//!     the value stays the same (n = #2 f(a, b) with a changing at 50 and
//!     b at 51 and f unchanged at 51 updates at 53, not at 52; IEEE
//!     1364-2005 6.1.3 schedules on a change of the value). Delayed
//!     drivers read signals that all change at one known time
//!   - $rtoi of a constant: iverilog folds it to a constant that stays
//!     signed in an unsigned expression (($rtoi(-2.5) >>> 1) ^ u with an
//!     unsigned u gives ffffffff, not 7fffffff); the argument reads a
//!     variable
//!   - -0 against 0 (iverilog's unary minus of a real 0.0 gives 0.0, not
//!     -0.0, and its constant folding drops the sign of -0.0): equal in
//!     the comparison
//!   - case with a signed selector narrower than its items, even through
//!     $unsigned (see case_with)
//!   - zero delays in delay specifications (#0, #(2, 0)): whether a net
//!     glitches within a time step depends on the evaluation order
//!   - X for an all-x top digit of %h/%o (see same_tok)
//!   - $monitor lines when only the strength of a net changed (see
//!     drop_same_monitor)
//!   - divisions with operands of more than 64 bits: vvp's wide division
//!     is very slow or wrong when the divisor has some 65 to 90
//!     significant bits and the quotient 48 or more (128'hff..ff divided
//!     by a 65-bit divisor gives 2**64 - 1); such operands are cast to
//!     64 bits (see div_opnds)

use std::io::Write;
use std::path::Path;
use std::process::Command;

use super::ref_gen::gen;
use super::{parallel, private_dir, run_cmd, say, work_dir, Common, Failure, Report};

const USAGE: &str = "\
usage: cargo xtask fuzz-ref [N_SEEDS] [FIRST_SEED] [OPTIONS]

Random Verilog designs run in iverilog and in Talos; outputs must be equal.
Each seed gives a 4-state design SEED (talos --no-jit and --jit) and a
2-state design SEEDt (--jit --two-state and --no-jit). Default: 100 seeds
from 0. With --emit, SEED prints the 4-state design and SEEDt (--emit-two)
the 2-state one.

options (environment variables in parentheses):
  --modes M             comma-separated subset of int,jit,two (MODES;
                        default all)
  --emit-two SEED       print the 2-state design of SEED and exit
";

#[derive(Clone, Debug)]
pub struct Options {
    pub common: Common,
    /// subset of int, jit, two
    pub modes: Vec<String>,
    pub iverilog: String,
    pub vvp: String,
}

impl Options {
    pub fn new(n: u64, first: u64) -> Options {
        Options {
            common: Common::new(n, first, 30),
            modes: std::env::var("MODES")
                .unwrap_or_else(|_| "int,jit,two".into())
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            iverilog: "iverilog".into(),
            vvp: "vvp".into(),
        }
    }
}

pub fn main(args: &[String]) -> i32 {
    let mut o = Options::new(100, 0);
    let usage = format!("{USAGE}{}", super::COMMON_HELP);
    let extra = match super::parse_args(args, &usage, &mut o.common, &["--modes", "--emit-two"]) {
        Ok(x) => x,
        Err(code) => return code,
    };
    for (opt, v) in extra {
        if opt == "--modes" {
            o.modes = v.split(',').map(|s| s.trim().to_string()).collect();
        } else {
            match v.parse() {
                Ok(s) => {
                    print!("{}", gen(s, true));
                    return 0;
                }
                Err(_) => {
                    eprintln!("--emit-two: not a number: {v}");
                    return 2;
                }
            }
        }
    }
    if let Some(s) = o.common.emit {
        print!("{}", gen(s, false));
        return 0;
    }
    if let Some(m) = o.modes.iter().find(|m| !matches!(m.as_str(), "int" | "jit" | "two")) {
        eprintln!("unknown mode: {m} (int, jit, two)");
        return 2;
    }
    super::status(run(&o, &mut std::io::stdout()))
}

/// run the seeds of `o`, printing failures and a summary line to `log`
pub fn run(o: &Options, log: &mut dyn Write) -> Result<Report, String> {
    let c = &o.common;
    super::check_tools(&[&c.talos, Path::new(&o.iverilog), Path::new(&o.vvp)])?;
    let dir = work_dir(c.dir.as_deref(), "talos-fuzz-ref")?;
    let cases: Vec<(u64, bool)> = (c.first..c.first + c.n)
        .flat_map(|s| [(s, false), (s, true)])
        .collect();
    let mut rep = Report::default();
    parallel(&cases, c.jobs, |&(s, two)| check(o, &dir, s, two), |i, bad| {
        let (s, two) = cases[i];
        let id = format!("{s}{}", if two { "t" } else { "" });
        rep.cases += 1;
        if bad.is_empty() {
            rep.passed += 1;
        }
        for (mode, msg) in bad {
            let line = format!("seed {id} [{mode}] {msg}");
            say(log, &line);
            rep.failures.push(Failure {
                name: format!("seed-{id}:{mode}"),
                line,
            });
        }
    });
    let _ = std::fs::remove_dir(&dir);
    if dir.is_dir() && !rep.failures.is_empty() {
        say(log, &format!("kept failing cases in {}", dir.display()));
    }
    say(
        log,
        &format!(
            "fuzz-ref: {} seeds ({} designs), {} mismatches",
            c.n,
            rep.cases,
            rep.failures.len()
        ),
    );
    Ok(rep)
}

/// run one design: the failing modes with their messages
fn check(o: &Options, dir: &Path, seed: u64, two: bool) -> Vec<(String, String)> {
    let c = &o.common;
    let d = dir.join(format!("s{seed}{}", if two { "t" } else { "" }));
    if let Err(e) = private_dir(&d) {
        return vec![("setup".into(), format!("cannot create {}: {e}", d.display()))];
    }
    let v = d.join("top.v");
    let vvp = d.join("top.vvp");
    let bad = check_in(o, &d, &v, &vvp, seed, two);
    if bad.is_empty() || !c.keep {
        let _ = std::fs::remove_dir_all(&d);
    }
    bad
}

fn check_in(
    o: &Options,
    d: &Path,
    v: &Path,
    vvp: &Path,
    seed: u64,
    two: bool,
) -> Vec<(String, String)> {
    let c = &o.common;
    let kept = |m: String| {
        if c.keep {
            format!("{m} ({})", v.display())
        } else {
            m
        }
    };
    if let Err(e) = std::fs::write(v, gen(seed, two)) {
        return vec![("setup".into(), format!("cannot write {}: {e}", v.display()))];
    }
    let r = run_cmd(
        Command::new(&o.iverilog)
            .args(["-g2012", "-gstrict-expr-width", "-o"])
            .arg(vvp)
            .arg(v)
            .current_dir(d),
        c.timeout,
    );
    if r.code != Some(0) {
        return vec![("ivl-compile".into(), kept(head(&r.text, 500)))];
    }
    let r = run_cmd(Command::new(&o.vvp).arg("-n").arg(vvp).current_dir(d), c.timeout);
    if r.code != Some(0) || r.timed_out {
        let t = if r.timed_out { "TIMEOUT".into() } else { r.text };
        return vec![("ivl-run".into(), kept(head(&t, 300)))];
    }
    let reference = drop_same_monitor(&clean_ivl(&r.text));
    let want = |m: &str| o.modes.iter().any(|x| x == m);
    let mut modes: Vec<(&str, &[&str])> = Vec::new();
    if !two {
        if want("int") {
            modes.push(("int", &["--no-jit"]));
        }
        if want("jit") {
            modes.push(("jit", &["--jit"]));
        }
    } else {
        if want("two") {
            modes.push(("two", &["--jit", "--two-state"]));
        }
        if want("int") {
            modes.push(("int", &["--no-jit"]));
        }
    }
    let mut bad = Vec::new();
    for (name, fl) in modes {
        // (the JIT runs with lower compilation thresholds for some seeds,
        // see jit::jit_env: the processes of short runs get compiled too)
        let env = if name == "int" { &[][..] } else { super::jit::jit_env(seed) };
        let r = run_cmd(
            Command::new(&c.talos)
                .arg("run")
                .args(fl)
                .arg(v)
                .current_dir(d)
                .envs(env.iter().copied()),
            c.timeout,
        );
        let out = if r.timed_out { "TIMEOUT".to_string() } else { r.text };
        let out = drop_same_monitor(&out);
        if let Some((i, x, y)) = first_diff(&reference, &out) {
            let env: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v} ")).collect();
            bad.push((
                name.to_string(),
                kept(format!("{}line {i}: ivl={x:?} talos={y:?}", env.concat())),
            ));
        }
    }
    bad
}

/// the first `n` bytes of `s` (at a character boundary)
fn head(s: &str, n: usize) -> String {
    let mut e = n.min(s.len());
    while !s.is_char_boundary(e) {
        e -= 1;
    }
    s[..e].to_string()
}

fn clean_ivl(out: &str) -> String {
    out.lines()
        .filter(|l| !l.contains("$finish called") && !l.starts_with("VCD info"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// iverilog's $monitor also prints when only the strength of a net
/// changed: drop M lines whose values equal the previous M line's
fn drop_same_monitor(out: &str) -> String {
    let mut res = Vec::new();
    let mut last: Option<Vec<&str>> = None;
    for l in out.lines() {
        if l.starts_with("M ") {
            let vals: Vec<&str> = l.split_whitespace().skip(2).collect();
            if last.as_ref() == Some(&vals) {
                continue;
            }
            last = Some(vals);
        }
        res.push(l);
    }
    res.join("\n")
}

fn same_tok(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    // iverilog prints a partial-x top hex/octal digit of an operator result
    // as X even when all its bits are x (5'bxxxxx + 1 in %h: Xx); IEEE
    // 1800-2017 21.2.1.3 says x
    if a.len() == b.len()
        && a.chars()
            .zip(b.chars())
            .all(|(p, q)| p == q || matches!((p, q), ('X', 'x') | ('Z', 'z')))
    {
        return true;
    }
    // reals: iverilog converts integers of more than 53 bits to real with
    // rounding errors and prints -0.0 as 0.0 (only tokens that look like
    // reals: a decimal point or an exponent sign, so that integers in
    // other bases such as 0e1 and 0e2 still differ)
    // -0 and 0: iverilog's unary minus of a real 0.0 gives 0.0, not
    // -0.0, and its constant folding drops the sign of -0.0
    let zero = |t: &str| t.trim_matches('|').parse::<f64>().is_ok_and(|f| f == 0.0);
    if zero(a) && zero(b) {
        return true;
    }
    let realish = |t: &str| {
        let l = t.to_ascii_lowercase();
        l.contains('.') || l.contains("e+") || l.contains("e-") || l.contains("inf") || l.contains("nan")
    };
    if !realish(a) || !realish(b) {
        return false;
    }
    let (Ok(fa), Ok(fb)) = (
        a.trim_matches('|').parse::<f64>(),
        b.trim_matches('|').parse::<f64>(),
    ) else {
        return false;
    };
    fa == fb || (fa - fb).abs() <= 1e-12 * fa.abs().max(fb.abs())
}

fn same_line(x: &str, y: &str) -> bool {
    let (xs, ys): (Vec<&str>, Vec<&str>) = (x.split_whitespace().collect(), y.split_whitespace().collect());
    xs.len() == ys.len() && xs.iter().zip(&ys).all(|(a, b)| same_tok(a, b))
}

/// the first differing line: (index from 0, reference, talos)
fn first_diff(a: &str, b: &str) -> Option<(usize, String, String)> {
    let (al, bl): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    for i in 0..al.len().max(bl.len()) {
        let x = al.get(i).copied().unwrap_or("<eof>");
        let y = bl.get(i).copied().unwrap_or("<eof>");
        if !same_line(x, y) {
            return Some((i, x.into(), y.into()));
        }
    }
    None
}
