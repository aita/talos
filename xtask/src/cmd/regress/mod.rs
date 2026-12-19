//! `cargo xtask regress`: the single regression entry point.
//!
//! Builds talos (and xtask) with a zero-warning check, then runs the suites
//! of a tier (see `suites::all`), each in a private temporary directory,
//! optionally several at a time. Every test result is classified against
//! the suite's expected-failure list in tests/expected/ (see `expected`).
//! Exit status 1 on any unexpected failure, a failed build or a build
//! warning; 2 on a usage error.

mod expected;
mod suites;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use crate::json::Json;
use crate::util::{nproc, read_lossy, repo_root};
use expected::Expected;
use suites::{Env, Suite, Test, Tier};

const HELP: &str = "\
usage: cargo xtask regress [TIER] [OPTIONS]
       tests/regress.sh [TIER] [OPTIONS]

TIER:
  quick   (default) build, cargo test, cli.sh, E1/E2/DPI (default engine,
          i.e. the JIT, and --no-jit), SV
  full    quick + E1/E2/DPI with --two-state, VPI, FST, COVDB, UVM (if
          UVM_HOME is set), MIPS, fuzz-jit and fuzz-ref (cargo xtask
          fuzz-jit / fuzz-ref) with fixed seed ranges
  ext     the external suites sv-tests (SV_TESTS) and ivtest (IVTEST)
  all     full + ext

OPTIONS:
  --only A,B     run only these suites (a name also selects its mode
                 variants in the tier: e2 = e2, e2-interp, ...)
  -j, --jobs N   run up to N suites in parallel (default 1)
  --timeout S    timeout of each simulator run in the E1/E2/SV/DPI/VPI
                 scripts (TEST_TIMEOUT; default 20, or 60 with -j > 1:
                 parallel suites slow single runs down)
  --json FILE    write all counts and unexpected failures as JSON
  --keep         keep the per-suite temporary directories (logs, outputs)
  -v, --verbose  print each suite's full output when it finishes
  --no-build     do not run cargo build first
  --list         list the suites and exit
  --talos BIN    talos binary (default $TALOS or target/release/talos)
  --uvm-home D   uvm-core checkout (default $UVM_HOME)
  --sv-tests D   sv-tests checkout (default $SV_TESTS)
  --ivtest D     iverilog's ivtest directory (default $IVTEST)

Expected failures: tests/expected/SUITE.txt (two-state-e1.txt etc. for the
--two-state suites), one `test-name  # reason` per line.
";

struct Opts {
    tiers: Vec<Tier>,
    tier_name: String,
    only: Vec<String>,
    jobs: usize,
    timeout: Option<u32>,
    json: Option<PathBuf>,
    keep: bool,
    verbose: bool,
    build: bool,
    list: bool,
    talos: Option<PathBuf>,
    uvm_home: Option<PathBuf>,
    sv_tests: Option<PathBuf>,
    ivtest: Option<PathBuf>,
}

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        tiers: vec![Tier::Quick],
        tier_name: "quick".into(),
        only: Vec::new(),
        jobs: 1,
        timeout: None,
        json: None,
        keep: false,
        verbose: false,
        build: true,
        list: false,
        talos: std::env::var_os("TALOS").map(PathBuf::from),
        uvm_home: std::env::var_os("UVM_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
        sv_tests: std::env::var_os("SV_TESTS")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
        ivtest: std::env::var_os("IVTEST")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
    };
    let mut it = args.iter();
    let mut tier_seen = false;
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            match inline.clone() {
                Some(v) => Ok(v),
                None => it
                    .next()
                    .cloned()
                    .ok_or(format!("option '{name}' needs a value")),
            }
        };
        match flag {
            "-h" | "--help" => return Err(String::new()),
            "--only" => o.only.extend(
                value(flag)?
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(String::from),
            ),
            "-j" | "--jobs" => {
                o.jobs = value(flag)?
                    .parse()
                    .map_err(|_| "invalid value for -j".to_string())?
            }
            j if j.starts_with("-j") && j.len() > 2 => {
                o.jobs = j[2..]
                    .parse()
                    .map_err(|_| format!("invalid option '{j}'"))?
            }
            "--timeout" => {
                o.timeout = Some(
                    value(flag)?
                        .parse()
                        .map_err(|_| "invalid value for --timeout".to_string())?,
                )
            }
            "--json" => o.json = Some(value(flag)?.into()),
            "--keep" => o.keep = true,
            "-v" | "--verbose" => o.verbose = true,
            "--no-build" => o.build = false,
            "--list" => o.list = true,
            "--talos" => o.talos = Some(value(flag)?.into()),
            "--uvm-home" => o.uvm_home = Some(value(flag)?.into()),
            "--sv-tests" => o.sv_tests = Some(value(flag)?.into()),
            "--ivtest" => o.ivtest = Some(value(flag)?.into()),
            t if !t.starts_with('-') && !tier_seen => {
                tier_seen = true;
                o.tier_name = t.to_string();
                o.tiers = match t {
                    "quick" => vec![Tier::Quick],
                    "full" => vec![Tier::Quick, Tier::Full],
                    "ext" => vec![Tier::Ext],
                    "all" => vec![Tier::Quick, Tier::Full, Tier::Ext],
                    _ => return Err(format!("unknown tier '{t}' (quick, full, ext, all)")),
                };
            }
            _ => return Err(format!("unknown argument '{a}'")),
        }
    }
    o.jobs = o.jobs.max(1);
    Ok(o)
}

/// the suites to run: the tier's, narrowed by --only
fn select(o: &Opts) -> Result<Vec<Suite>, String> {
    let all = suites::all();
    let in_tier: Vec<Suite> = all
        .iter()
        .filter(|s| o.tiers.contains(&s.tier))
        .copied()
        .collect();
    if o.only.is_empty() {
        return Ok(in_tier);
    }
    let matches =
        |s: &Suite, n: &str| s.id == n || s.id.strip_prefix(n).is_some_and(|r| r.starts_with('-'));
    let mut sel: Vec<&'static str> = Vec::new();
    for n in &o.only {
        if n == "build" {
            continue;
        }
        let mut m: Vec<&Suite> = in_tier.iter().filter(|s| matches(s, n)).collect();
        if m.is_empty() {
            // a suite of another tier, named exactly
            m = all.iter().filter(|s| s.id == n.as_str()).collect();
        }
        if m.is_empty() {
            let names: Vec<&str> = all.iter().map(|s| s.id).collect();
            return Err(format!(
                "unknown suite '{n}' (suites: build, {})",
                names.join(", ")
            ));
        }
        sel.extend(m.iter().map(|s| s.id));
    }
    Ok(all.into_iter().filter(|s| sel.contains(&s.id)).collect())
}

#[derive(PartialEq, Clone, Copy)]
enum Status {
    Ok,
    Fail,
    /// failures, but the expected list is a placeholder: not counted
    Info,
    Skipped,
    NotRun,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Fail => "FAIL",
            Status::Info => "info",
            Status::Skipped => "skipped",
            Status::NotRun => "not run",
        }
    }
}

struct Outcome {
    id: String,
    status: Status,
    skip_reasons: Vec<String>,
    passed: usize,
    /// failures not in the expected list (or, for Info suites, all failures)
    unexpected: Vec<Test>,
    xfail: Vec<String>,
    /// passed but listed as expected to fail
    xpass: Vec<String>,
    /// listed but not run
    stale: Vec<String>,
    skipped: usize,
    expected_file: Option<String>,
    notes: Vec<String>,
    warnings: Vec<String>,
    seconds: f64,
    dir: Option<PathBuf>,
}

impl Outcome {
    fn new(id: &str) -> Outcome {
        Outcome {
            id: id.into(),
            status: Status::NotRun,
            skip_reasons: vec![],
            passed: 0,
            unexpected: vec![],
            xfail: vec![],
            xpass: vec![],
            stale: vec![],
            skipped: 0,
            expected_file: None,
            notes: vec![],
            warnings: vec![],
            seconds: 0.0,
            dir: None,
        }
    }
}

fn run_suite(s: &Suite, env: &Env, base: &Path) -> Outcome {
    let mut o = Outcome::new(s.id);
    let missing = suites::missing(s, env);
    if !missing.is_empty() {
        o.status = Status::Skipped;
        o.skip_reasons = missing;
        return o;
    }
    let dir = base.join(s.id);
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        o.status = Status::Fail;
        o.unexpected.push(Test {
            name: "(setup)".into(),
            pass: false,
            detail: vec![format!("{}: {e}", dir.display())],
        });
        return o;
    }
    let t0 = Instant::now();
    let raw = suites::run(s, env, &dir);
    o.seconds = t0.elapsed().as_secs_f64();
    o.dir = Some(dir);
    let file = s.expected_file();
    let exp = Expected::load(&env.root.join("tests/expected").join(&file));
    if exp.exists {
        o.expected_file = Some(format!("tests/expected/{file}"));
    }
    // external suites are informational until their list is filled in
    let info = exp.placeholder || (s.tier == Tier::Ext && !exp.exists);
    o.passed = raw.anon_pass;
    o.skipped = raw.skipped;
    o.notes = raw.notes;
    o.warnings = raw.warnings;
    let mut seen = std::collections::BTreeSet::new();
    for t in raw.tests {
        seen.insert(t.name.clone());
        match (t.pass, exp.tests.contains_key(&t.name)) {
            (true, false) => o.passed += 1,
            (true, true) => {
                o.passed += 1;
                o.xpass.push(t.name)
            }
            (false, true) => o.xfail.push(t.name),
            (false, false) => o.unexpected.push(t),
        }
    }
    o.stale = exp
        .tests
        .keys()
        .filter(|n| !seen.contains(*n))
        .cloned()
        .collect();
    o.status = if !o.warnings.is_empty() || (!o.unexpected.is_empty() && !info) {
        Status::Fail
    } else if !o.unexpected.is_empty() {
        Status::Info
    } else {
        Status::Ok
    };
    if info {
        o.notes.push(match exp.exists {
            true => format!("informational: tests/expected/{file} is a placeholder"),
            false => format!("informational: no tests/expected/{file}"),
        });
    }
    o
}

fn fmt_time(s: f64) -> String {
    if s >= 60.0 {
        format!("{}m{:02}s", (s / 60.0) as u64, (s % 60.0) as u64)
    } else {
        format!("{s:.1}s")
    }
}

fn line(o: &Outcome) -> String {
    let n = |v: usize| {
        if o.status == Status::Skipped {
            "-".to_string()
        } else {
            v.to_string()
        }
    };
    format!(
        "{:<14} {:<8} {:>6} {:>5} {:>6} {:>6} {:>5} {:>8}",
        o.id,
        o.status.label(),
        n(o.passed),
        n(o.unexpected.len()),
        n(o.xfail.len()),
        n(o.xpass.len()),
        n(o.skipped),
        if o.status == Status::Skipped {
            "-".into()
        } else {
            fmt_time(o.seconds)
        }
    )
}

pub fn main(args: &[String]) -> i32 {
    let o = match parse_args(args) {
        Ok(o) => o,
        Err(e) if e.is_empty() => {
            print!("{HELP}");
            return 0;
        }
        Err(e) => {
            eprintln!("regress: {e}\n");
            eprint!("{HELP}");
            return 2;
        }
    };
    if o.list {
        println!(
            "{:<14} {:<6} {:<20} description",
            "suite", "tier", "expected failures"
        );
        println!(
            "{:<14} {:<6} {:<20} cargo build --release --workspace, no warnings",
            "build", "all", "-"
        );
        for s in suites::all() {
            println!(
                "{:<14} {:<6} {:<20} {}",
                s.id,
                s.tier.name(),
                s.expected_file(),
                s.desc
            );
        }
        return 0;
    }
    let sel = match select(&o) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("regress: {e}");
            return 2;
        }
    };
    let root = repo_root();
    let abs = |p: PathBuf| {
        if p.is_absolute() {
            p
        } else {
            std::env::current_dir().unwrap_or_default().join(p)
        }
    };
    let env = Env {
        talos: abs(o
            .talos
            .clone()
            .unwrap_or_else(|| root.join("target/release/talos"))),
        uvm_home: o.uvm_home.clone().map(abs),
        sv_tests: o.sv_tests.clone().map(abs),
        ivtest: o.ivtest.clone().map(abs),
        inner_jobs: nproc(),
        test_timeout: o.timeout.unwrap_or(if o.jobs > 1 { 60 } else { 20 }),
        root: root.clone(),
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!("talos-regress-{}-{stamp}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&base) {
        eprintln!("regress: cannot create {}: {e}", base.display());
        return 2;
    }
    let t0 = Instant::now();
    let ids: Vec<&str> = sel.iter().map(|s| s.id).collect();
    println!(
        "regress {}: {} (-j {}, work dir {})",
        o.tier_name,
        ids.join(" "),
        o.jobs,
        base.display()
    );

    // ------------------------------------------------------------ build
    let mut build = Outcome::new("build");
    let mut build_ok = true;
    if o.build {
        let t = Instant::now();
        let log = base.join("build.log");
        let (ok, warns, text) = suites::build(&env, &log);
        build.seconds = t.elapsed().as_secs_f64();
        build.warnings = warns;
        build_ok = ok;
        if !ok {
            let v: Vec<&str> = text
                .lines()
                .filter(|l| l.starts_with("error"))
                .take(12)
                .collect();
            build.unexpected.push(Test {
                name: "cargo build".into(),
                pass: false,
                detail: v.iter().map(|s| s.to_string()).collect(),
            });
        } else {
            build.passed = 1;
        }
        build.status = if ok && build.warnings.is_empty() {
            Status::Ok
        } else {
            Status::Fail
        };
        println!("{}", line(&build));
    } else {
        build.status = Status::Skipped;
        build.skip_reasons.push("--no-build".into());
    }
    if build_ok && !env.talos.is_file() {
        build_ok = false;
        build.status = Status::Fail;
        build.unexpected.push(Test {
            name: "talos binary".into(),
            pass: false,
            detail: vec![format!("{} not found", env.talos.display())],
        });
    }

    // ------------------------------------------------------------ suites
    let results: Mutex<Vec<Option<Outcome>>> = Mutex::new(sel.iter().map(|_| None).collect());
    if build_ok {
        let mut order: Vec<usize> = (0..sel.len()).collect();
        if o.jobs > 1 {
            order.sort_by_key(|&i| std::cmp::Reverse(sel[i].weight));
        }
        let queue = Mutex::new(order.into_iter());
        let print = Mutex::new(());
        std::thread::scope(|sc| {
            for _ in 0..o.jobs.min(sel.len()) {
                sc.spawn(|| loop {
                    let Some(i) = queue.lock().unwrap().next() else {
                        break;
                    };
                    let r = run_suite(&sel[i], &env, &base);
                    {
                        let _g = print.lock().unwrap();
                        println!("{}", line(&r));
                        if o.verbose {
                            if let Some(d) = &r.dir {
                                print!("{}", read_lossy(&d.join("log.txt")));
                            }
                        }
                    }
                    results.lock().unwrap()[i] = Some(r);
                });
            }
        });
    }
    let mut outs: Vec<Outcome> = vec![build];
    for (i, r) in results.into_inner().unwrap().into_iter().enumerate() {
        outs.push(r.unwrap_or_else(|| Outcome::new(sel[i].id)));
    }
    let total = t0.elapsed().as_secs_f64();
    let code = report(&o, &outs, total);
    if let Some(p) = &o.json {
        let j = to_json(&o, &outs, total, code);
        if let Err(e) = std::fs::write(p, j.render()) {
            eprintln!("regress: cannot write {}: {e}", p.display());
        }
    }
    if o.keep {
        println!("kept: {}", base.display());
    } else {
        let _ = std::fs::remove_dir_all(&base);
    }
    code
}

/// print the final table and details; returns the exit status
fn report(o: &Opts, outs: &[Outcome], total: f64) -> i32 {
    println!();
    println!(
        "{:<14} {:<8} {:>6} {:>5} {:>6} {:>6} {:>5} {:>8}",
        "suite", "status", "pass", "fail", "xfail", "xpass", "skip", "time"
    );
    for r in outs {
        println!("{}", line(r));
    }
    let sum = |f: &dyn Fn(&Outcome) -> usize| outs.iter().map(f).sum::<usize>();
    let fails = sum(&|r| {
        if r.status == Status::Fail {
            r.unexpected.len() + r.warnings.len()
        } else {
            0
        }
    });
    println!(
        "{:<14} {:<8} {:>6} {:>5} {:>6} {:>6} {:>5} {:>8}",
        "total",
        if fails > 0 || outs.iter().any(|r| r.status == Status::Fail) {
            "FAIL"
        } else {
            "ok"
        },
        sum(&|r| r.passed),
        sum(&|r| if r.status == Status::Fail {
            r.unexpected.len()
        } else {
            0
        }),
        sum(&|r| r.xfail.len()),
        sum(&|r| r.xpass.len()),
        sum(&|r| r.skipped),
        fmt_time(total)
    );
    let mut failed = false;
    for r in outs {
        if !r.warnings.is_empty() {
            failed = true;
            println!("\n{}: {} warning(s):", r.id, r.warnings.len());
            for w in r.warnings.iter().take(20) {
                println!("  {w}");
            }
        }
        if r.status == Status::Fail && !r.unexpected.is_empty() {
            failed = true;
            println!("\n{}: {} unexpected failure(s):", r.id, r.unexpected.len());
            for t in r.unexpected.iter().take(30) {
                println!("  {}", t.name);
                for d in t.detail.iter().take(8) {
                    println!("      {d}");
                }
            }
            if r.unexpected.len() > 30 {
                println!("  ... and {} more", r.unexpected.len() - 30);
            }
        }
        if r.status == Status::Info {
            println!(
                "\n{}: {} failure(s), informational only (not counted)",
                r.id,
                r.unexpected.len()
            );
        }
        if !r.xpass.is_empty() {
            let f = r.expected_file.as_deref().unwrap_or("the expected list");
            println!("\n{}: newly passing (remove from {f}):", r.id);
            for n in &r.xpass {
                println!("  {n}");
            }
        }
        if !r.stale.is_empty() && o.only.is_empty() {
            let f = r.expected_file.as_deref().unwrap_or("the expected list");
            println!("\n{}: listed in {f} but not run (stale entries?):", r.id);
            for n in r.stale.iter().take(20) {
                println!("  {n}");
            }
        }
        if r.status == Status::Skipped && r.id != "build" {
            println!("\n{}: skipped: {}", r.id, r.skip_reasons.join("; "));
        }
        if r.status == Status::NotRun {
            failed = true;
            println!("\n{}: not run (the build failed)", r.id);
        }
        for n in &r.notes {
            println!("{}: note: {n}", r.id);
        }
    }
    if failed && !o.keep {
        println!("\n(rerun with --keep to keep the logs and outputs, -v to print them)");
    }
    println!(
        "\nregress {}: {}",
        o.tier_name,
        if failed { "FAILED" } else { "passed" }
    );
    i32::from(failed)
}

fn to_json(o: &Opts, outs: &[Outcome], total: f64, code: i32) -> Json {
    let suites = outs
        .iter()
        .map(|r| {
            let unexpected = r
                .unexpected
                .iter()
                .map(|t| {
                    Json::obj()
                        .with("name", Json::str(&t.name))
                        .with("diff", Json::strs(&t.detail))
                        .build()
                })
                .collect();
            let info = r.status == Status::Info;
            Json::obj()
                .with("id", Json::str(&r.id))
                .with("status", Json::str(r.status.label()))
                .with("informational", Json::Bool(info))
                .with("seconds", Json::Num(r.seconds))
                .with("passed", Json::int(r.passed))
                .with(
                    "failed_unexpectedly",
                    Json::int(if info { 0 } else { r.unexpected.len() }),
                )
                .with(
                    "failed_informational",
                    Json::int(if info { r.unexpected.len() } else { 0 }),
                )
                .with("failed_as_expected", Json::int(r.xfail.len()))
                .with("newly_passing", Json::strs(&r.xpass))
                .with("skipped", Json::int(r.skipped))
                .with("skip_reasons", Json::strs(&r.skip_reasons))
                .with("warnings", Json::strs(&r.warnings))
                .with(
                    "expected_list",
                    r.expected_file
                        .as_deref()
                        .map(Json::str)
                        .unwrap_or(Json::Null),
                )
                .with("stale_expected", Json::strs(&r.stale))
                .with("notes", Json::strs(&r.notes))
                // informational failures can be thousands: names only
                .with(
                    if info {
                        "informational_failures"
                    } else {
                        "unexpected"
                    },
                    if info {
                        Json::Arr(r.unexpected.iter().map(|t| Json::str(&t.name)).collect())
                    } else {
                        Json::Arr(unexpected)
                    },
                )
                .build()
        })
        .collect();
    Json::obj()
        .with("tier", Json::str(&o.tier_name))
        .with("exit_status", Json::Int(code as i64))
        .with("seconds", Json::Num(total))
        .with("suites", Json::Arr(suites))
        .build()
}
