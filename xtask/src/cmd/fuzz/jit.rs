//! `cargo xtask fuzz-jit`: differential fuzzing of the JIT. Random designs
//! run in the interpreter and with --jit; outputs must be equal. Two
//! generators share the seeds: the typed one of jit_gen.rs (signed and
//! 2-state types, widths up to 130 bits, every kind of select, memories,
//! functions, case/casez/casex/case inside, several clock domains and
//! combinational logic, see there) and the one here (4-state values, x/z
//! constants, constant-count loops, case/if, NBA clock domains, blocking
//! assignments in clocked blocks that change a variable only for a moment,
//! statements of threads). In both, processes count how often they run: a
//! process the interpreter runs counts how often clocked variables wake it
//! up; compiled processes sensitive to the same signals count how often
//! they run.
//!
//! The JIT compiles the general (4-state) versions of processes only after
//! the interpreter ran them a few times; the run under test lowers those
//! thresholds for three seeds in four (jit_env), so that short runs reach
//! that code too.
//!
//! The reference is the interpreter (`talos run --no-jit`); with
//! `--ref-flags` (and `--ref-talos`, another build, say) it is
//! `REF_TALOS run REF_FLAGS` instead, e.g. to compare `--jit --two-state`
//! against an earlier build.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use super::rng::Rng;
use super::{parallel, private_dir, run_cmd, say, work_dir, Common, Failure, Report};

const USAGE: &str = "\
usage: cargo xtask fuzz-jit [N_SEEDS] [FIRST_SEED] [OPTIONS]

Random designs run in the reference (talos run --no-jit) and with FLAGS
(--jit); outputs must be equal. Default: 200 seeds from 1. Designs the
reference rejects or does not finish (combinational loops) are skipped.
The run under test gets TALOS_JIT_LAZY / TALOS_JIT_RESPEC for three seeds
in four (printed with a mismatch).

options (environment variables in parentheses):
  --flags F             flags of the run under test (FLAGS; default --jit)
  --ref-talos BIN       the reference binary (REF_TALOS; default: --talos)
  --ref-flags F         flags of the reference run (REF_FLAGS; default
                        --no-jit), e.g. compare --jit --two-state with an
                        earlier build:
                          --ref-talos old/talos --ref-flags '--jit --two-state'
                          --flags '--jit --two-state'
";

#[derive(Clone, Debug)]
pub struct Options {
    pub common: Common,
    pub flags: Vec<String>,
    pub ref_talos: Option<PathBuf>,
    pub ref_flags: Vec<String>,
}

impl Options {
    pub fn new(n: u64, first: u64) -> Options {
        let words = |v: &str, d: &str| -> Vec<String> {
            std::env::var(v)
                .unwrap_or_else(|_| d.into())
                .split_whitespace()
                .map(str::to_string)
                .collect()
        };
        Options {
            // (5 s per reference run; the run under test gets 3 times as
            // much: parallel seeds slow single runs down)
            common: Common::new(n, first, 5),
            flags: words("FLAGS", "--jit"),
            ref_talos: std::env::var_os("REF_TALOS").map(PathBuf::from),
            ref_flags: words("REF_FLAGS", "--no-jit"),
        }
    }
}

pub fn main(args: &[String]) -> i32 {
    let mut o = Options::new(200, 1);
    let usage = format!("{USAGE}{}", super::COMMON_HELP);
    let extra = match super::parse_args(args, &usage, &mut o.common, &["--flags", "--ref-flags", "--ref-talos"]) {
        Ok(x) => x,
        Err(code) => return code,
    };
    for (opt, v) in extra {
        let words = v.split_whitespace().map(str::to_string).collect();
        match opt.as_str() {
            "--flags" => o.flags = words,
            "--ref-flags" => o.ref_flags = words,
            _ => o.ref_talos = Some(PathBuf::from(v)),
        }
    }
    if let Some(s) = o.common.emit {
        print!("{}", gen_seed(s));
        return 0;
    }
    super::status(run(&o, &mut std::io::stdout()))
}

/// the design of `seed`: of the typed generator (jit_gen.rs) or of the
/// one here
pub fn gen_seed(seed: u64) -> String {
    let mut r = Rng::new(seed ^ 0x6a17_7e57);
    if r.random() < 0.65 {
        // (`-` before a negative literal is not a decrement)
        super::jit_gen::Gen::new(Rng::new(seed)).gen().replace("(--", "(- -")
    } else {
        Gen::new(seed).gen()
    }
}

/// environment of the run under test of `seed`: the JIT compiles the
/// general (4-state) versions of processes only after the interpreter ran
/// them TALOS_JIT_LAZY times and specializes them after TALOS_JIT_RESPEC
/// entries; short runs need lower limits to reach that code
pub fn jit_env(seed: u64) -> &'static [(&'static str, &'static str)] {
    match seed % 4 {
        0 => &[],
        1 => &[("TALOS_JIT_LAZY", "0")],
        2 => &[("TALOS_JIT_LAZY", "1"), ("TALOS_JIT_RESPEC", "1")],
        _ => &[("TALOS_JIT_LAZY", "2"), ("TALOS_JIT_RESPEC", "4")],
    }
}

enum Outcome {
    Pass,
    Skip,
    Fail(String),
}

/// run the seeds of `o`, printing failures and a summary line to `log`
pub fn run(o: &Options, log: &mut dyn Write) -> Result<Report, String> {
    let c = &o.common;
    let ref_talos = o.ref_talos.clone().unwrap_or_else(|| c.talos.clone());
    super::check_tools(&[&c.talos, &ref_talos])?;
    let dir = work_dir(c.dir.as_deref(), "talos-fuzz-jit")?;
    let seeds: Vec<u64> = (c.first..c.first + c.n).collect();
    let mut rep = Report::default();
    let one = |&s: &u64| -> Outcome {
        let d = dir.join(format!("s{s}"));
        if let Err(e) = private_dir(&d) {
            return Outcome::Fail(format!("cannot create {}: {e}", d.display()));
        }
        let p = d.join(format!("f{s}.sv"));
        if let Err(e) = std::fs::write(&p, gen_seed(s)) {
            return Outcome::Fail(format!("cannot write {}: {e}", p.display()));
        }
        let sim = |bin: &PathBuf, flags: &[String], t: Duration, env: &[(&str, &str)]| {
            let r = run_cmd(
                Command::new(bin)
                    .arg("run")
                    .args(flags)
                    .arg(&p)
                    .current_dir(&d)
                    .envs(env.iter().copied()),
                t,
            );
            if r.timed_out {
                "TIMEOUT".to_string()
            } else {
                r.text
            }
        };
        let a = sim(&ref_talos, &o.ref_flags, c.timeout, &[]);
        let res = if a == "TIMEOUT" || a.to_lowercase().contains("error") {
            // not a usable design (e.g. a combinational loop)
            Outcome::Skip
        } else {
            let env = jit_env(s);
            let b = sim(&c.talos, &o.flags, c.timeout * 3, env);
            if a == b {
                Outcome::Pass
            } else {
                let (n, x, y) = first_diff(&a, &b);
                let env: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v} ")).collect();
                Outcome::Fail(format!(
                    "outputs differ ({}talos run {}), line {n}: ref={x:?} test={y:?}{}",
                    env.concat(),
                    o.flags.join(" "),
                    if c.keep { format!(" ({})", p.display()) } else { String::new() }
                ))
            }
        };
        if !matches!(res, Outcome::Fail(_)) || !c.keep {
            let _ = std::fs::remove_dir_all(&d);
        }
        res
    };
    parallel(&seeds, c.jobs, one, |i, r| {
        rep.cases += 1;
        match r {
            Outcome::Pass => rep.passed += 1,
            Outcome::Skip => rep.skipped += 1,
            Outcome::Fail(m) => {
                let line = format!("seed {}: {m}", seeds[i]);
                say(log, &line);
                rep.failures.push(Failure {
                    name: format!("seed-{}", seeds[i]),
                    line,
                });
            }
        }
    });
    // (removed unless it holds kept cases or was not empty)
    let _ = std::fs::remove_dir(&dir);
    if dir.is_dir() && !rep.failures.is_empty() {
        say(log, &format!("kept failing cases in {}", dir.display()));
    }
    say(
        log,
        &format!(
            "fuzz-jit: {} seeds, {} skipped (reference timeout or error), {} mismatches",
            c.n,
            rep.skipped,
            rep.failures.len()
        ),
    );
    Ok(rep)
}

/// the first differing line: (line number from 1, reference, test)
fn first_diff(a: &str, b: &str) -> (usize, String, String) {
    let (al, bl): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    for i in 0..al.len().max(bl.len()) {
        let x = al.get(i).copied().unwrap_or("<eof>");
        let y = bl.get(i).copied().unwrap_or("<eof>");
        if x != y {
            return (i + 1, x.into(), y.into());
        }
    }
    // (only line endings differ)
    (0, String::new(), String::new())
}

struct Gen {
    rng: Rng,
    /// widths of the variables
    w: HashMap<String, u32>,
    /// variables expressions may read: combinational processes read only
    /// variables of clocked processes and of earlier combinational ones
    rd: Vec<String>,
}

impl Gen {
    fn new(seed: u64) -> Gen {
        Gen {
            rng: Rng::new(seed),
            w: HashMap::new(),
            rd: Vec::new(),
        }
    }

    fn konst(&mut self, w: u32) -> String {
        let r = &mut self.rng;
        if r.random() < 0.25 {
            let b: String = (0..w.min(12)).map(|_| r.char_of("01xz")).collect();
            return format!("{w}'b{b}");
        }
        format!("{w}'h{:x}", r.bits(w.min(64)))
    }

    fn expr(&mut self, d: u32) -> String {
        let r = self.rng.random();
        if d > 2 || r < 0.3 {
            return if self.rng.random() < 0.7 {
                self.rng.choice(&self.rd)
            } else {
                let w = self.rng.choice(&[1, 4, 8, 16]);
                self.konst(w)
            };
        }
        let (a, b) = (self.expr(d + 1), self.expr(d + 1));
        match self.rng.randint(0, 9) {
            0 => format!("({a} ? {b} : {})", self.expr(d + 1)),
            1 => format!("{{{a}, {b}}}"),
            2 => format!("(~{a})"),
            3 => {
                let n = self.rng.choice(&self.rd);
                let i = self.rng.below(self.w[&n] as u64);
                format!("{n}[{i}]")
            }
            _ => {
                let op = self.rng.choice(&[
                    "+", "-", "&", "|", "^", "==", "!=", "<", "===", "<<", ">>", "&&", "||",
                ]);
                format!("({a} {op} {b})")
            }
        }
    }

    fn stmt(&mut self, d: u32, targets: &[String], op: &str) -> String {
        let r = self.rng.random();
        if d > 1 || r < 0.5 {
            let t = self.rng.choice(targets);
            return format!("{t} {op} {};", self.expr(0));
        }
        if r < 0.7 {
            let c = self.expr(0);
            let x = self.stmt(d + 1, targets, op);
            let y = self.stmt(d + 1, targets, op);
            return format!("if ({c}) begin {x} end else begin {y} end");
        }
        if r < 0.85 {
            let sel = self.expr(0);
            let mut items = Vec::new();
            for _ in 0..self.rng.randint(1, 3) {
                let c = self.konst(4);
                items.push(format!("{c}: begin {} end", self.stmt(d + 1, targets, op)));
            }
            let def = self.stmt(d + 1, targets, op);
            return format!("case ({sel}) {} default: begin {def} end endcase", items.join(" "));
        }
        let t = self.rng.choice(targets);
        if op == "=" {
            // (no reads of the target: the interpreter re-runs an always @*
            // that reads what it writes)
            let n = self.rng.randint(1, 6.min(self.w[&t] as i64));
            return format!("for (int i = 0; i < {n}; i++) {t}[i] = ({} + i);", self.expr(0));
        }
        let n = self.rng.randint(1, 6);
        format!("for (int i = 0; i < {n}; i++) {t} {op} {t} + {} + i;", self.expr(0))
    }

    fn gen(&mut self) -> String {
        let nv = self.rng.randint(3, 8) as usize;
        let vs: Vec<(String, u32)> = (0..nv)
            .map(|i| (format!("v{i}"), self.rng.choice(&[1, 3, 8, 13, 32, 64, 65, 100])))
            .collect();
        self.w.extend(vs.iter().cloned());
        self.rd = vs.iter().map(|v| v.0.clone()).collect();
        let ff: Vec<String> = vs[..nv / 2 + 1].iter().map(|v| v.0.clone()).collect();
        let cb: Vec<String> = vs[nv / 2 + 1..].iter().map(|v| v.0.clone()).collect();
        // variables clocked blocks assign with =, each in one block only:
        // values that change for a moment (b = 5; ... b = old) wake
        // combinational readers in the interpreter, even if the final value
        // is the old one
        let nb = self.rng.choice(&[0, 0, 1, 2, 3]);
        let bvs: Vec<(String, u32)> = (0..nb)
            .map(|i| (format!("b{i}"), self.rng.choice(&[1, 4, 8, 64, 65, 100])))
            .collect();
        self.w.extend(bvs.iter().cloned());
        let bnames: Vec<String> = bvs.iter().map(|v| v.0.clone()).collect();
        let mut out: Vec<String> = vec![
            "module top;".into(),
            "  reg clk = 0;".into(),
            "  reg [7:0] mem [0:7];".into(),
        ];
        for (n, w) in vs.iter().chain(&bvs) {
            out.push(format!("  reg [{}:0] {n};", w - 1));
        }
        let mut blocks: Vec<Vec<String>> = vec![Vec::new(); self.rng.randint(1, 3) as usize];
        for n in &bnames {
            let k = self.rng.index(blocks.len());
            blocks[k].push(n.clone());
        }
        for own in &blocks {
            // (a clocked block reads only the other blocks' non-blocking
            // targets and its own blocking ones: reading another block's
            // would race)
            self.rd = ff.iter().chain(own).cloned().collect();
            let mut body: Vec<String> = Vec::new();
            for _ in 0..self.rng.randint(1, 4) {
                body.push(self.stmt(0, &ff, "<="));
            }
            for b in own {
                let wb = self.w[b];
                let k = self.rng.index(body.len() + 1);
                let first = if self.rng.random() < 0.5 { self.konst(wb) } else { self.expr(0) };
                // (back to x, the value it starts with: the change lasts a
                // moment)
                let last = match self.rng.index(4) {
                    0 | 1 => format!("{wb}'bx"),
                    2 => self.expr(0),
                    _ => self.konst(wb),
                };
                let mid = self.stmt(1, std::slice::from_ref(b), "=");
                let mut glitch = vec![format!("{b} = {first};"), mid, format!("{b} = {last};")];
                if self.rng.random() < 0.3 {
                    glitch = vec![format!("if ({}) begin {} end", self.expr(0), glitch.join(" "))];
                }
                body.splice(k..k, glitch);
            }
            out.push(format!("  always @(posedge clk) begin {} end", body.join(" ")));
        }
        self.rd = ff.iter().chain(&bnames).cloned().collect();
        for n in &cb {
            let mut body = format!("{n} = {}; {}", self.expr(0), self.stmt(1, std::slice::from_ref(n), "="));
            if !bvs.is_empty() && self.rng.random() < 0.5 {
                // (=== tells whether it ran: x inputs give known results)
                let (b, w) = self.rng.choice(&bvs);
                let e = self.expr(0);
                body = format!("{n} = ({b} === {w}'bx) + {e}; {}", self.stmt(1, std::slice::from_ref(n), "="));
            }
            // (always @* with a for loop: the interpreter's sensitivity
            // includes the loop variable, and the process wakes itself up
            // forever)
            let kw = if body.contains("for (") { "always_comb" } else { "always @*" };
            out.push(format!("  {kw} begin {body} end"));
            self.rd.push(n.clone());
        }
        // a process the interpreter runs (real arithmetic) counting how
        // often clocked variables wake it: on every change, even one lasting
        // a moment
        let ffb: Vec<String> = ff.iter().chain(&bnames).cloned().collect();
        let k = self.rng.randint(0, 3.min(ff.len() + nb) as i64) as usize;
        let watch = self.rng.sample(&ffb, k);
        if !watch.is_empty() {
            out.push("  real wk = 0;".into());
            let terms: String = watch
                .iter()
                .map(|n| format!(" + ({n} !== {}'bx)", self.w[n]))
                .collect();
            out.push(format!("  always @* wk = wk + 1.0{terms};"));
        }
        // several processes sensitive to the same signals, counting how
        // often they run: only when a signal they wait on changes (the
        // settle pass after a clock edge must not run them again, nor must
        // another reader of the signal running wake them)
        // (combinational signals assigned once: one assigned twice changes
        // for a moment whenever it runs, which compiled code does not
        // report; none that depend on blocking targets: see below)
        let rd_all = std::mem::replace(&mut self.rd, ff.clone());
        let mut pool = ffb.clone();
        for i in 0..self.rng.randint(0, 2) {
            let g = format!("g{i}");
            let wg = self.rng.choice(&[1, 4, 8, 65]);
            self.w.insert(g.clone(), wg);
            let e = self.expr(0);
            out.push(if self.rng.random() < 0.5 {
                format!("  wire [{}:0] {g} = {e};", wg - 1)
            } else {
                format!("  reg [{}:0] {g}; always @* {g} = {e};", wg - 1)
            });
            pool.push(g);
        }
        self.rd = rd_all;
        let k = self.rng.randint(0, 2.min(pool.len()) as i64) as usize;
        let sigs = self.rng.sample(&pool, k);
        let mut cnt = Vec::new();
        let ncnt = if sigs.is_empty() { 0 } else { self.rng.randint(2, 5) };
        for i in 0..ncnt {
            let c = format!("c{i}");
            cnt.push(c.clone());
            out.push(format!("  integer {c} = 0;"));
            let k = self.rng.randint(1, sigs.len() as i64) as usize;
            let sg = self.rng.sample(&sigs, k);
            match self.rng.randint(0, 2) {
                0 => out.push(format!("  always @({}) {c} = {c} + 1;", sg.join(" or "))),
                1 => {
                    out.push(format!("  reg [3:0] e{i};"));
                    let x: Vec<String> = sg.iter().map(|n| format!("{n}[0]")).collect();
                    out.push(format!("  always @* begin {c} = {c} + 1; e{i} = {}; end", x.join(" ^ ")));
                }
                _ => out.push(format!(
                    "  always @({}) {c} = {c} + ({} === {}'bx) + 1;",
                    sg.join(" or "),
                    sg[0],
                    self.w[&sg[0]]
                )),
            }
        }
        if !bvs.is_empty() {
            // (combinational values that depend on blocking targets change
            // in the same time step as the clock edge: reading them would
            // race)
            self.rd = ff.clone();
        }
        out.push(format!("  always @(posedge clk) mem[v0[2:0]] <= {};", self.expr(0)));
        out.push("  initial begin".into());
        // (some clocked variables start x and may stay x: a settled
        // always @* whose inputs never change must not run, as in the
        // interpreter)
        for (n, w) in &vs[..nv / 2 + 1] {
            if self.rng.random() < 0.6 {
                out.push(format!("    {n} = {w}'h{:x};", self.rng.bits((*w).min(64))));
            }
        }
        out.push(format!("    repeat ({}) begin", self.rng.randint(5, 40)));
        out.push("      #1 clk = 1; #1 clk = 0;".into());
        let t = self.rng.choice(&ff);
        out.push(format!("      {t} = {};", self.expr(0)));
        let fmts: Vec<&str> = (0..nv + nb + 1)
            .map(|_| self.rng.choice(&["%b", "%h", "%d"]))
            .collect();
        let names: Vec<&str> = vs.iter().chain(&bvs).map(|v| v.0.as_str()).collect();
        out.push(format!(
            "      $display(\"{}\", {}, mem[v0[2:0]]);",
            fmts.join(" "),
            names.join(", ")
        ));
        if !watch.is_empty() {
            out.push("      $display(\"wk %0.0f\", wk);".into());
        }
        if !cnt.is_empty() {
            out.push(format!(
                "      $display(\"cnt{}\", {});",
                " %0d".repeat(cnt.len()),
                cnt.join(", ")
            ));
        }
        out.push("    end".into());
        out.push("    $finish;".into());
        out.push("  end".into());
        out.push("endmodule".into());
        out.join("\n") + "\n"
    }
}
