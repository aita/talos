//! The regression suites: what each one runs, which tools it needs, and how
//! its per-test results are read back.
//!
//! Script suites (tests/run_*.sh) are run with `RESULTS=FILE`, which makes
//! them append one `PASS name` / `FAIL name` line per test to FILE; the
//! first lines of each failure's diff come from the `--- name` blocks the
//! scripts print after their summary line.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::{csv_records, read_lossy, run_logged, which};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Tier {
    Quick,
    Full,
    Ext,
}

impl Tier {
    pub fn name(self) -> &'static str {
        match self {
            Tier::Quick => "quick",
            Tier::Full => "full",
            Tier::Ext => "ext",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Kind {
    /// `cargo test --release`
    CargoTest,
    /// a bash script run with FLAGS set
    Script {
        path: &'static str,
        flags: &'static str,
    },
    /// examples/mips/run.sh with TALOS_FLAGS set
    Mips {
        flags: &'static str,
    },
    /// tests/fuzz_jit.py with a fixed seed range
    FuzzJit,
    /// tests/fuzz_ref.py with a fixed seed range
    FuzzRef,
    SvTests,
    Ivtest,
}

#[derive(Clone, Copy)]
pub struct Suite {
    pub id: &'static str,
    pub tier: Tier,
    pub kind: Kind,
    /// expected-failure list in tests/expected/ (default: ID.txt)
    pub expected: Option<&'static str>,
    pub desc: &'static str,
    /// rough relative run time, to start long suites first with -j
    pub weight: u32,
}

impl Suite {
    pub fn expected_file(&self) -> String {
        self.expected
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}.txt", self.id))
    }
}

/// fixed fuzzing seed ranges: (number of seeds, first seed)
pub const FUZZ_JIT_SEEDS: (u64, u64) = (200, 1);
pub const FUZZ_REF_SEEDS: (u64, u64) = (200, 0);

pub fn all() -> Vec<Suite> {
    use Kind::*;
    use Tier::*;
    let s = |id, tier, kind, expected, weight, desc| Suite {
        id,
        tier,
        kind,
        expected,
        desc,
        weight,
    };
    let sc = |path, flags| Script { path, flags };
    vec![
        s(
            "cargo-test",
            Quick,
            CargoTest,
            None,
            3,
            "cargo test --release (tests/cli.rs, unit tests)",
        ),
        s(
            "cli",
            Quick,
            sc("tests/cli.sh", ""),
            None,
            1,
            "command line: options, errors, exit codes",
        ),
        s(
            "e1",
            Quick,
            sc("tests/run_e1.sh", ""),
            None,
            2,
            "E1 Verilog vs iverilog, default engine (JIT)",
        ),
        s(
            "e1-interp",
            Quick,
            sc("tests/run_e1.sh", "--no-jit"),
            None,
            2,
            "E1 Verilog vs iverilog, --no-jit",
        ),
        s(
            "e2",
            Quick,
            sc("tests/run_e2.sh", ""),
            None,
            2,
            "E2 iverilog compatibility, default engine (JIT)",
        ),
        s(
            "e2-interp",
            Quick,
            sc("tests/run_e2.sh", "--no-jit"),
            None,
            2,
            "E2 iverilog compatibility, --no-jit",
        ),
        s(
            "dpi",
            Quick,
            sc("tests/run_dpi.sh", ""),
            None,
            2,
            "DPI-C, default engine (JIT)",
        ),
        s(
            "dpi-interp",
            Quick,
            sc("tests/run_dpi.sh", "--no-jit"),
            None,
            2,
            "DPI-C, --no-jit",
        ),
        s(
            "sv",
            Quick,
            sc("tests/run_sv.sh", ""),
            None,
            6,
            "SystemVerilog features, --no-jit and --jit",
        ),
        s(
            "e1-two-state",
            Full,
            sc("tests/run_e1.sh", "--two-state"),
            Some("two-state-e1.txt"),
            2,
            "E1, --two-state",
        ),
        s(
            "e2-two-state",
            Full,
            sc("tests/run_e2.sh", "--two-state"),
            Some("two-state-e2.txt"),
            2,
            "E2, --two-state",
        ),
        s(
            "dpi-two-state",
            Full,
            sc("tests/run_dpi.sh", "--two-state"),
            Some("two-state-dpi.txt"),
            2,
            "DPI-C, --two-state",
        ),
        s(
            "vpi",
            Full,
            sc("tests/run_vpi.sh", ""),
            None,
            3,
            "VPI C modules and cocotb",
        ),
        s(
            "fst",
            Full,
            sc("tests/run_fst.sh", ""),
            None,
            1,
            "FST vs VCD dumps",
        ),
        s(
            "covdb",
            Full,
            sc("tests/run_cov_db.sh", ""),
            None,
            1,
            "coverage database flow",
        ),
        s(
            "uvm",
            Full,
            sc("tests/run_uvm.sh", ""),
            None,
            8,
            "UVM testbenches (needs UVM_HOME)",
        ),
        s(
            "mips",
            Full,
            Mips { flags: "" },
            None,
            5,
            "MIPS example CPU, default engine (JIT)",
        ),
        s(
            "fuzz-jit",
            Full,
            FuzzJit,
            None,
            4,
            "JIT vs interpreter fuzzing, fixed seeds",
        ),
        s(
            "fuzz-ref",
            Full,
            FuzzRef,
            None,
            9,
            "iverilog vs talos fuzzing, fixed seeds",
        ),
        s(
            "sv-tests",
            Ext,
            SvTests,
            Some("sv-tests.txt"),
            20,
            "CHIPS Alliance sv-tests (SV_TESTS)",
        ),
        s(
            "ivtest",
            Ext,
            Ivtest,
            Some("ivtest.txt"),
            20,
            "Icarus Verilog ivtest (IVTEST)",
        ),
    ]
}

/// settings shared by all suites of a run
pub struct Env {
    pub root: PathBuf,
    pub talos: PathBuf,
    pub uvm_home: Option<PathBuf>,
    pub sv_tests: Option<PathBuf>,
    pub ivtest: Option<PathBuf>,
    /// parallel jobs inside a suite (external suites)
    pub inner_jobs: usize,
    /// TEST_TIMEOUT for the scripts (seconds per simulator run)
    pub test_timeout: u32,
}

pub struct Test {
    pub name: String,
    pub pass: bool,
    pub detail: Vec<String>,
}

/// what a suite run produced, before expected failures are applied
#[derive(Default)]
pub struct Raw {
    pub tests: Vec<Test>,
    /// passes without a test name (fuzzers report only counts)
    pub anon_pass: usize,
    /// parts the suite itself skipped
    pub skipped: usize,
    pub notes: Vec<String>,
    /// compiler warnings
    pub warnings: Vec<String>,
}

/// why a suite cannot run here (missing tools or inputs); empty if it can
pub fn missing(s: &Suite, env: &Env) -> Vec<String> {
    let mut m = Vec::new();
    let tools: &[&str] = match (s.kind, s.id) {
        (Kind::CargoTest, _) => &["cargo"],
        (Kind::Script { .. }, id) if id.starts_with("e1") || id.starts_with("e2") || id == "sv" => {
            &["iverilog", "vvp"]
        }
        (Kind::Script { .. }, id) if id.starts_with("dpi") || id == "vpi" => &["cc"],
        (Kind::Script { .. }, "fst") => &["fst2vcd"],
        (Kind::Script { .. }, _) => &[],
        (Kind::Mips { .. }, _) => &[
            "iverilog",
            "vvp",
            "clang",
            "ld.lld",
            "llvm-objdump",
            "cc",
        ],
        (Kind::FuzzJit, _) => &["python3"],
        (Kind::FuzzRef, _) => &["python3", "iverilog", "vvp"],
        (Kind::SvTests | Kind::Ivtest, _) => &[],
    };
    let mut tools: Vec<&str> = tools.to_vec();
    tools.push("bash");
    for t in tools {
        if t == "cc" {
            let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
            if which(&cc).is_none() {
                m.push(format!("{cc} (C compiler) not found"));
            }
        } else if t == "cargo" {
            // (cargo xtask runs under cargo)
        } else if which(t).is_none() {
            m.push(format!("{t} not found"));
        }
    }
    let dir_ok = |p: &Option<PathBuf>| p.as_ref().is_some_and(|p| p.is_dir());
    match s.kind {
        Kind::Script { .. } if s.id == "uvm" => {
            if !env
                .uvm_home
                .as_ref()
                .is_some_and(|p| p.join("src/uvm_pkg.sv").is_file())
            {
                m.push(
                    "UVM_HOME not set or not a uvm-core checkout (set UVM_HOME or --uvm-home)"
                        .into(),
                );
            }
        }
        Kind::SvTests if !dir_ok(&env.sv_tests) => {
            m.push("sv-tests checkout not found (set SV_TESTS or --sv-tests)".into())
        }
        Kind::Ivtest if !dir_ok(&env.ivtest) => {
            m.push("ivtest directory not found (set IVTEST or --ivtest)".into())
        }
        _ => {}
    }
    m
}

/// run suite `s` with its private directory `out`; the full output is in
/// `out/log.txt`
pub fn run(s: &Suite, env: &Env, out: &Path) -> Raw {
    let log = out.join("log.txt");
    match s.kind {
        Kind::CargoTest => cargo_test(env, out, &log),
        Kind::Script { path, flags } => script(s, env, out, &log, path, flags),
        Kind::Mips { flags } => mips(env, out, &log, flags),
        Kind::FuzzJit => fuzz_jit(env, out, &log),
        Kind::FuzzRef => fuzz_ref(env, out, &log),
        Kind::SvTests => ext(env, out, &log, true),
        Kind::Ivtest => ext(env, out, &log, false),
    }
}

/// this xtask binary (the scripts run its tools through $XTASK). After
/// the initial build replaced the file, /proc/self/exe names it
/// "PATH (deleted)"; the new binary is at PATH.
fn xtask_exe() -> PathBuf {
    let p = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("xtask"));
    let s = p.to_string_lossy();
    match s.strip_suffix(" (deleted)") {
        Some(orig) => PathBuf::from(orig),
        None => p,
    }
}

/// a command with the common environment: TALOS, XTASK, private TMPDIR
fn command(env: &Env, out: &Path, prog: &str) -> Command {
    let mut c = Command::new(prog);
    c.current_dir(&env.root)
        .env("TALOS", &env.talos)
        .env("XTASK", xtask_exe())
        .env("TMPDIR", out);
    c
}

/// `cargo build --release --workspace`: (success, warnings, log text)
pub fn build(env: &Env, log: &Path) -> (bool, Vec<String>, String) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut c = Command::new(cargo);
    c.current_dir(&env.root)
        .args(["build", "--release", "--workspace"]);
    let ok = run_logged(&mut c, log);
    let text = read_lossy(log);
    (ok, warnings(&text), text)
}

/// compiler and cargo warnings in cargo output (not the "generated N
/// warnings" summaries)
fn warnings(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| {
            l.starts_with("warning")
                && !l.contains(" generated ")
                && !l.contains("warnings emitted")
        })
        .map(str::to_string)
        .collect()
}

fn cargo_test(env: &Env, out: &Path, log: &Path) -> Raw {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut c = command(env, out, &cargo);
    c.args(["test", "--release"]);
    let ok = run_logged(&mut c, log);
    let text = read_lossy(log);
    let mut r = Raw {
        warnings: warnings(&text),
        ..Raw::default()
    };
    // failure output: "---- NAME stdout ----" blocks
    let mut details: Vec<(String, Vec<String>)> = Vec::new();
    for l in text.lines() {
        if let Some(n) = l
            .strip_prefix("---- ")
            .and_then(|x| x.strip_suffix(" stdout ----"))
        {
            details.push((n.to_string(), Vec::new()));
        } else if l == "failures:" || l.starts_with("test result:") {
            details.push((String::new(), Vec::new()));
        } else if let Some(d) = details.last_mut() {
            if d.1.len() < 12 {
                d.1.push(l.to_string());
            }
        }
    }
    for l in text.lines() {
        let Some(rest) = l.strip_prefix("test ") else {
            continue;
        };
        let Some((name, res)) = rest.rsplit_once(" ... ") else {
            continue;
        };
        match res.trim() {
            "ok" => r.tests.push(Test {
                name: name.into(),
                pass: true,
                detail: vec![],
            }),
            "ignored" => r.skipped += 1,
            _ => {
                let detail = details
                    .iter()
                    .find(|d| d.0 == name)
                    .map(|d| d.1.clone())
                    .unwrap_or_default();
                r.tests.push(Test {
                    name: name.into(),
                    pass: false,
                    detail,
                });
            }
        }
    }
    if !ok && r.tests.iter().all(|t| t.pass) {
        r.tests.push(Test {
            name: "(cargo test)".into(),
            pass: false,
            detail: tail(&text, 12),
        });
    }
    r
}

fn script(s: &Suite, env: &Env, out: &Path, log: &Path, path: &str, flags: &str) -> Raw {
    let results = out.join("results.txt");
    let mut c = command(env, out, "bash");
    c.arg(path)
        .env("FLAGS", flags)
        .env("OUT", out.join("out"))
        .env("RESULTS", &results)
        .env("DIFFN", "12")
        .env("TEST_TIMEOUT", env.test_timeout.to_string());
    if let Some(u) = &env.uvm_home {
        c.env("UVM_HOME", u);
    }
    let ok = run_logged(&mut c, log);
    let text = read_lossy(log);
    let blocks = fail_blocks(&text);
    let mut r = Raw::default();
    for l in read_lossy(&results).lines() {
        let Some((st, name)) = l.split_once(' ') else {
            continue;
        };
        let pass = st == "PASS";
        let detail = if pass {
            vec![]
        } else {
            blocks
                .iter()
                .find(|b| b.0 == name)
                .map(|b| b.1.clone())
                .unwrap_or_default()
        };
        r.tests.push(Test {
            name: name.to_string(),
            pass,
            detail,
        });
    }
    // scripts without per-test output: the "--- name" blocks are the
    // failures, "NAME: P passed, F failed" gives the passes
    if r.tests.is_empty() {
        for (name, detail) in &blocks {
            r.tests.push(Test {
                name: name.clone(),
                pass: false,
                detail: detail.clone(),
            });
        }
        match summary_counts(&text) {
            Some((p, _, _)) => r.anon_pass = p,
            None if ok => r.tests.push(Test {
                name: s.id.into(),
                pass: true,
                detail: vec![],
            }),
            None => {}
        }
    }
    if let Some((_, _, sk)) = summary_counts(&text) {
        r.skipped += sk;
    }
    for l in text.lines() {
        if l.contains(" skipped") && !l.contains(" passed,") && !l.starts_with(['<', '>', ' ']) {
            r.notes.push(l.trim().to_string());
        }
    }
    if !ok && r.tests.iter().all(|t| t.pass) {
        r.tests.push(Test {
            name: format!("({path} exit status)"),
            pass: false,
            detail: tail(&text, 12),
        });
    }
    r
}

/// a failure name as the scripts' RESULTS lines write it: "NAME (what)"
/// becomes NAME:what, spaces become _
pub fn norm_name(h: &str) -> String {
    let h = h.trim();
    let h = match (h.rfind(" ("), h.ends_with(')')) {
        (Some(i), true) => format!("{}:{}", &h[..i], &h[i + 2..h.len() - 1]),
        _ => h.to_string(),
    };
    h.replace(' ', "_")
}

/// the "--- NAME" blocks the scripts print for failures: (name, first lines)
fn fail_blocks(text: &str) -> Vec<(String, Vec<String>)> {
    let mut v: Vec<(String, Vec<String>)> = Vec::new();
    for l in text.lines() {
        match l.strip_prefix("--- ") {
            Some(h) if !h.trim().is_empty() => v.push((norm_name(h), Vec::new())),
            _ => {
                if let Some(b) = v.last_mut() {
                    if b.1.len() < 12 {
                        b.1.push(l.to_string());
                    }
                }
            }
        }
    }
    v
}

/// "NAME: P passed, F failed[, S skipped]"
fn summary_counts(text: &str) -> Option<(usize, usize, usize)> {
    for l in text.lines().rev() {
        let Some((_, rest)) = l.split_once(": ") else {
            continue;
        };
        let mut nums = [None; 3];
        for part in rest.split(", ") {
            let mut w = part.split_whitespace();
            let (Some(n), Some(what), None) = (w.next(), w.next(), w.next()) else {
                continue;
            };
            let Ok(n) = n.parse::<usize>() else { continue };
            match what {
                "passed" => nums[0] = Some(n),
                "failed" => nums[1] = Some(n),
                "skipped" => nums[2] = Some(n),
                _ => {}
            }
        }
        if let [Some(p), Some(f), s] = nums {
            return Some((p, f, s.unwrap_or(0)));
        }
    }
    None
}

fn tail(text: &str, n: usize) -> Vec<String> {
    let v: Vec<&str> = text.lines().collect();
    v[v.len().saturating_sub(n)..]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn mips(env: &Env, out: &Path, log: &Path, flags: &str) -> Raw {
    let mut c = command(env, out, "bash");
    c.arg("examples/mips/run.sh")
        .env("SV", &env.talos)
        .env("TALOS_FLAGS", flags)
        .env("W", out.join("w"));
    let ok = run_logged(&mut c, log);
    let text = read_lossy(log);
    let mut r = Raw::default();
    if which("verilator").is_none() {
        r.notes
            .push("verilator not found: Verilator comparison skipped".into());
    }
    let mut table = false;
    for l in text.lines() {
        if l.starts_with("prog ") {
            table = true;
            continue;
        }
        if let Some(p) = l.strip_prefix("asm failed: ") {
            r.tests.push(Test {
                name: format!("asm:{p}"),
                pass: false,
                detail: vec![l.into()],
            });
            continue;
        }
        let Some(name) = l.split_whitespace().next() else {
            continue;
        };
        if table {
            let pass = l.trim_end().ends_with(" OK");
            r.tests.push(Test {
                name: name.into(),
                pass,
                detail: if pass { vec![] } else { vec![l.into()] },
            });
        }
    }
    if !ok && r.tests.iter().all(|t| t.pass) {
        r.tests.push(Test {
            name: "(run.sh exit status)".into(),
            pass: false,
            detail: tail(&text, 12),
        });
    }
    r
}

fn fuzz_jit(env: &Env, out: &Path, log: &Path) -> Raw {
    let (n, first) = FUZZ_JIT_SEEDS;
    let mut c = command(env, out, "python3");
    c.args([
        "-I",
        "tests/fuzz_jit.py",
        &n.to_string(),
        &first.to_string(),
    ])
    .env("FLAGS", "--jit");
    let ok = run_logged(&mut c, log);
    let text = read_lossy(log);
    let mut r = Raw::default();
    let mut skipped = 0;
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("seed ") {
            if let Some((s, _)) = rest.split_once(':') {
                r.tests.push(Test {
                    name: format!("seed-{s}"),
                    pass: false,
                    detail: vec![l.into()],
                });
            }
        } else if let Some(rest) = l.strip_prefix("fuzz_jit: ") {
            // "N seeds, K skipped (...), B mismatches"
            if let Some(k) = rest
                .split(", ")
                .nth(1)
                .and_then(|p| p.split_whitespace().next())
            {
                skipped = k.parse().unwrap_or(0);
            }
        }
    }
    r.skipped = skipped;
    r.anon_pass = (n as usize).saturating_sub(skipped + r.tests.len());
    r.notes.push(format!("seeds {first}..{}", first + n - 1));
    if !ok && r.tests.is_empty() {
        r.tests.push(Test {
            name: "(fuzz_jit.py exit status)".into(),
            pass: false,
            detail: tail(&text, 12),
        });
    }
    r
}

fn fuzz_ref(env: &Env, out: &Path, log: &Path) -> Raw {
    let (n, first) = FUZZ_REF_SEEDS;
    let mut c = command(env, out, "python3");
    c.args([
        "-I",
        "tests/fuzz_ref.py",
        &n.to_string(),
        &first.to_string(),
    ])
    .env("KEEP", out.join("keep"));
    let ok = run_logged(&mut c, log);
    let text = read_lossy(log);
    let mut r = Raw::default();
    // "seed S[t] [mode] message": one failure per design and mode
    let mut designs = BTreeSet::new();
    for l in text.lines() {
        let Some(rest) = l.strip_prefix("seed ") else {
            continue;
        };
        let mut w = rest.splitn(3, ' ');
        let (Some(s), Some(m)) = (w.next(), w.next()) else {
            continue;
        };
        designs.insert(s.to_string());
        let m = m.trim_matches(|c| c == '[' || c == ']');
        r.tests.push(Test {
            name: format!("seed-{s}:{m}"),
            pass: false,
            detail: vec![l.into()],
        });
    }
    // each seed gives a 4-state and a 2-state design
    r.anon_pass = (2 * n as usize).saturating_sub(designs.len());
    r.notes.push(format!(
        "seeds {first}..{} (4-state and 2-state designs)",
        first + n - 1
    ));
    if !ok && r.tests.is_empty() {
        r.tests.push(Test {
            name: "(fuzz_ref.py exit status)".into(),
            pass: false,
            detail: tail(&text, 12),
        });
    }
    r
}

fn ext(env: &Env, out: &Path, log: &Path, sv_tests: bool) -> Raw {
    let csv = out.join("results.csv");
    let jobs = env.inner_jobs.to_string();
    let mut c = command(env, out, &xtask_exe().to_string_lossy());
    let talos = env.talos.to_string_lossy().into_owned();
    if sv_tests {
        let p = env
            .sv_tests
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        c.args(["sv-tests", &p, "--talos", &talos, "--jobs", &jobs, "--csv"])
            .arg(&csv);
    } else {
        let p = env
            .ivtest
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        c.args(["ivtest", &p, "--talos", &talos, "-j", &jobs, "-o"])
            .arg(&csv);
    }
    let ok = run_logged(&mut c, log);
    let mut r = Raw::default();
    for rec in csv_records(&read_lossy(&csv)) {
        let get = |k: &str| rec.get(k).map(String::as_str).unwrap_or("");
        let res = get("result");
        let name = get("test").to_string();
        match res {
            "pass" => r.tests.push(Test {
                name,
                pass: true,
                detail: vec![],
            }),
            "skip" => r.skipped += 1,
            _ => {
                let kind = if sv_tests {
                    get("kind")
                } else {
                    get("category")
                };
                let detail: Vec<String> = std::iter::once(format!("{res}: {kind}"))
                    .chain(get("detail").lines().take(8).map(str::to_string))
                    .collect();
                r.tests.push(Test {
                    name,
                    pass: false,
                    detail,
                });
            }
        }
    }
    if !ok || r.tests.is_empty() {
        let text = read_lossy(log);
        r.tests.push(Test {
            name: "(runner exit status)".into(),
            pass: false,
            detail: tail(&text, 12),
        });
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_counts() {
        assert_eq!(norm_name("arrays (header)"), "arrays:header");
        assert_eq!(norm_name("cc basic_vpi.c"), "cc_basic_vpi.c");
        assert_eq!(norm_name("x.jit"), "x.jit");
        assert_eq!(
            summary_counts("E1: 3 passed, 1 failed\n--- a\n"),
            Some((3, 1, 0))
        );
        assert_eq!(
            summary_counts("VPI: 8 passed, 0 failed, 1 skipped"),
            Some((8, 0, 1))
        );
        let b = fail_blocks("E1: 0 passed, 1 failed\n--- t (cc)\n1c1\n< a\n---\n> b\n");
        assert_eq!(
            b,
            vec![(
                "t:cc".to_string(),
                vec!["1c1".into(), "< a".into(), "---".into(), "> b".into()]
            )]
        );
    }
}
