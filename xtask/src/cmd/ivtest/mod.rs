//! `cargo xtask ivtest`: run the Icarus Verilog regression suite (ivtest)
//! against Talos.
//!
//! ivtest is GPL-licensed and is NOT vendored: clone iverilog outside this
//! repository and pass the ivtest directory (or set IVTEST).
//!
//! The semantics mirror ivtest/vvp_reg.py + run_ivl.py (list
//! regress-vvp.list, one vvp_tests/<name>.json per test):
//!
//!   normal  compile + run; with a gold name the stdout must equal
//!           gold/<gold>-vvp-stdout.gold (a missing gold file means empty
//!           output); without one some stdout line must be exactly PASSED.
//!           A non-zero exit status is a failure.
//!   CE      compile error expected: pass iff `talos check` exits 1.
//!   EF      expected failure: like normal, but a non-zero exit status or
//!           a mismatch counts as a pass.
//!   NI      not implemented in iverilog: skipped.
//!
//! Only the simulator's stdout is compared with gold files (iverilog's own
//! diagnostics are worded differently). Skipped: NI tests, tests with VPI
//! sources, -E tests, tests passing vvp options other than +plusargs.
//! With --iverilog the list is run with iverilog + vvp instead (validates
//! the runner). Results: pass, fail, timeout, crash (signal, exit >= 128
//! or a Rust panic), skip.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::extlib::{self, json, proc, regex::Regex, text};

const HELP: &str = "\
usage: cargo xtask ivtest [IVTEST] [OPTIONS]

Run Icarus Verilog's ivtest suite against Talos and write one CSV row per
test (test,type,flags,result,category,detail) plus a summary.

  IVTEST            the ivtest directory (default: $IVTEST)
  -o, --csv FILE    CSV output (default ivtest.csv)
  --talos BIN       talos binary (default $TALOS or target/release/talos)
  --iverilog        run iverilog + vvp instead (validates the runner)
  --list FILE       list file(s) in IVTEST, repeatable (default
                    regress-vvp.list)
  -j, --jobs N      parallel runs (default: number of CPUs)
  --timeout S       per-run timeout in seconds (default 20)
  --filter REGEX    only tests whose name matches (Python re.search syntax)
";

struct Test {
    name: String,
    typ: String,
    source: String,
    args: Vec<String>,
    gold: Option<String>,
    vpi: bool,
    vvp_args: Vec<String>,
    vvp_ext: Vec<String>,
}

/// {name: json path} of a list file; later entries override earlier ones
fn read_list(path: &Path, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let t = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let t = text::latin1(&t).replace("\r\n", "\n").replace('\r', "\n");
    for line in t.split('\n') {
        let w = text::split_ws(line.split('#').next().unwrap_or(""));
        if w.len() >= 2 {
            match out.iter_mut().find(|e| e.0 == w[0]) {
                Some(e) => e.1 = w[1].into(),
                None => out.push((w[0].into(), w[1].into())),
            }
        }
    }
    Ok(())
}

fn load_tests(ivtest: &Path, lists: &[String]) -> Result<Vec<Test>, String> {
    let mut tests = Vec::new();
    for l in lists {
        read_list(&ivtest.join(l), &mut tests)?;
    }
    tests.sort();
    let mut res = Vec::new();
    for (name, jp) in tests {
        let p = ivtest.join(&jp);
        let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let d = json::parse(&t).map_err(|e| format!("{}: {e}", p.display()))?;
        let s = |k: &str| d.get(k).and_then(json::Value::as_str).map(String::from);
        let list = |k: &str| d.get(k).map(json::Value::strs).unwrap_or_default();
        let mut args = list("iverilog-args");
        args.push("-D__ICARUS_UNSIZED__".into());
        let source = s("source").ok_or_else(|| format!("{}: no source", p.display()))?;
        res.push(Test {
            name,
            typ: s("type").ok_or_else(|| format!("{}: no type", p.display()))?,
            source: if source.starts_with('/') { source } else { format!("ivltests/{source}") },
            args,
            gold: s("gold"),
            vpi: d.get("vpi-sources").is_some_and(json::Value::truthy),
            vvp_args: list("vvp-args"),
            vvp_ext: list("vvp-args-extended"),
        });
    }
    Ok(res)
}

/// iverilog flags as Talos options (iverilog spellings are aliases)
fn map_flags(args: &[String]) -> Vec<String> {
    // iverilog ignores specify blocks unless -gspecify is given (a later
    // -gspecify / -gno-specify in the test's arguments overrides this)
    let mut out = vec!["--no-specify".to_string()];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-s" && i + 1 < args.len() {
            out.extend([a.clone(), args[i + 1].clone()]);
            i += 1;
        } else if a == "-S" || a == "-u" || a.starts_with("-p") {
            // synthesis / iverilog-internal: ignored
        } else {
            out.push(a.clone());
        }
        i += 1;
    }
    out
}

struct Run {
    timeout: bool,
    rc: Option<i32>,
    out: Vec<u8>,
    err: Vec<u8>,
}

fn run(cmd: &[String], cwd: &Path, timeout: u64) -> Run {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]).current_dir(cwd);
    match proc::run(&mut c, Duration::from_secs(timeout), false) {
        Ok(o) => Run { timeout: o.timed_out(), rc: o.rc, out: o.stdout, err: o.stderr },
        Err(e) => {
            eprintln!("ivtest: cannot run {}: {e}", cmd[0]);
            std::process::exit(1);
        }
    }
}

/// the first non-blank line (matching `pat` if given), stripped, 200 chars
fn first_line(b: &[u8], pat: Option<&[&str]>) -> String {
    let s = text::latin1(b);
    for line in text::splitlines(&s) {
        if !text::strip(line).is_empty() && pat.is_none_or(|p| p.iter().any(|w| line.contains(w))) {
            return text::prefix(text::strip(line), 200).to_string();
        }
    }
    String::new()
}

fn diff_line(got: &[u8], want: &[u8]) -> String {
    let (g, w) = (text::latin1(got), text::latin1(want));
    let (g, w) = (text::splitlines(&g), text::splitlines(&w));
    for n in 0..g.len().max(w.len()) {
        let a = g.get(n).copied().unwrap_or("<EOF>");
        let b = w.get(n).copied().unwrap_or("<EOF>");
        if a != b {
            return format!(
                "line {}: got {} want {}",
                n + 1,
                text::repr(text::prefix(a, 80)),
                text::repr(text::prefix(b, 80))
            );
        }
    }
    "differs".into()
}

fn is_crash(rc: Option<i32>, err: &[u8]) -> bool {
    rc.is_some_and(|rc| rc < 0 || rc >= 128) || err.windows(11).any(|w| w == b"panicked at")
}

fn rc_str(rc: Option<i32>) -> String {
    rc.map_or("None".into(), |r| r.to_string())
}

/// heuristic root-cause bucket for a non-passing result (see README)
fn categorize(result: &str, d: &str) -> &'static str {
    if result == "crash" {
        return "talos panic/crash";
    }
    if result == "timeout" {
        return "timeout";
    }
    if d.starts_with("CE accepted") {
        return "accepts code that should fail to compile";
    }
    if d.starts_with("rc=") {
        let m = d.to_lowercase();
        let has = |ws: &[&str]| ws.iter().any(|w| m.contains(w));
        if m.contains("fatal") && !m.contains("error at time") && !m.contains("unsupported") {
            return "run-time $fatal/error from a self-checking test";
        }
        if has(&["unsupported", "not supported", "not implemented"]) {
            return "unsupported feature";
        }
        // syntax error|unexpected|expected .*, got|bad parameter override
        let expected_got = m.find("expected ").is_some_and(|i| m[i + 9..].contains(", got"));
        if has(&["syntax error", "unexpected", "bad parameter override"]) || expected_got {
            return "parse error";
        }
        if has(&["`timescale", "`begin_keywords", "undefined macro", "`include"]) {
            return "preprocessor/directive error";
        }
        if m.contains("error at time") {
            return "run-time error";
        }
        return "elaboration error";
    }
    if d.starts_with("no PASSED") {
        return if d.contains("FAILED") {
            "wrong result (self-check printed FAILED)"
        } else {
            "no PASSED/FAILED output"
        };
    }
    if d.starts_with("line") {
        if d.contains("$finish") {
            return "output differs: $finish/vvp message";
        }
        if ["WARNING:", "ERROR:", "ivltests/"].iter().any(|w| d.contains(w)) {
            return "output differs: diagnostic text";
        }
        return "output differs from gold";
    }
    "other"
}

struct Res {
    result: &'static str,
    detail: String,
}

fn res(result: &'static str, detail: impl Into<String>) -> Res {
    Res { result, detail: detail.into() }
}

const PANIC: &[&str] = &["panicked", "overflowed"];

fn run_test(t: &Test, ivtest: &Path, talos: &str, use_iverilog: bool, timeout: u64) -> Res {
    let typ = t.typ.as_str();
    if typ == "NI" {
        return res("skip", "NI (not implemented in iverilog)");
    }
    if t.vpi {
        return res("skip", "needs iverilog-vpi module");
    }
    if t.args.iter().any(|a| a == "-E") {
        return res("skip", "-E (preprocessor output)");
    }
    let plus: Vec<String> = t.vvp_ext.iter().filter(|a| a.starts_with('+')).cloned().collect();
    if !t.vvp_args.is_empty() || plus.len() != t.vvp_ext.len() {
        return res("skip", "vvp-specific options");
    }
    // a scratch directory per test, so that tests writing files do not
    // race; the ivtest entries are linked into it so that relative paths
    // such as ivltests/foo.v and gold/ resolve
    let tmp = match extlib::make_temp_dir("ivt_") {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ivtest: cannot create a temporary directory: {e}");
            std::process::exit(1);
        }
    };
    let r = run_in(t, ivtest, talos, use_iverilog, timeout, &tmp, &plus);
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

fn run_in(t: &Test, ivtest: &Path, talos: &str, use_iverilog: bool, timeout: u64, tmp: &Path, plus: &[String]) -> Res {
    if let Ok(rd) = std::fs::read_dir(ivtest) {
        for e in rd.flatten() {
            if e.file_name() != "work" {
                let _ = std::os::unix::fs::symlink(e.path(), tmp.join(e.file_name()));
            }
        }
    }
    let _ = std::fs::create_dir(tmp.join("work"));
    let typ = t.typ.as_str();
    let cmd = |pre: &[&str], flags: Vec<String>, post: &[String]| -> Vec<String> {
        let mut v: Vec<String> = pre.iter().map(|s| s.to_string()).collect();
        v.extend(flags);
        v.push(t.source.clone());
        v.extend(post.iter().cloned());
        v
    };
    let r = if use_iverilog {
        let r = run(&cmd(&["iverilog", "-o", "work/a.out"], t.args.clone(), &[]), tmp, timeout);
        if r.timeout {
            return res("timeout", "compile");
        }
        if typ == "CE" {
            let ok = r.rc != Some(0) && !is_crash(r.rc, &r.err);
            return if ok { res("pass", "") } else { res("fail", "CE accepted") };
        }
        if r.rc != Some(0) {
            return res("fail", format!("compile: {}", first_line(&r.err, None)));
        }
        let mut c = vec!["vvp".to_string(), "work/a.out".into()];
        c.extend(plus.iter().cloned());
        run(&c, tmp, timeout)
    } else if typ == "CE" {
        let r = run(&cmd(&[talos, "check"], map_flags(&t.args), &[]), tmp, timeout);
        return if r.timeout {
            res("timeout", "")
        } else if is_crash(r.rc, &r.err) {
            let d = first_line(&r.err, Some(PANIC));
            res("crash", if d.is_empty() { format!("rc={}", rc_str(r.rc)) } else { d })
        } else if r.rc == Some(1) {
            res("pass", first_line(&r.err, None))
        } else {
            res("fail", format!("CE accepted (rc={})", rc_str(r.rc)))
        };
    } else {
        run(&cmd(&[talos, "run"], map_flags(&t.args), plus), tmp, timeout)
    };

    // the run finished (or timed out): judge like run_ivl.check_run_outputs
    let ef = typ == "EF";
    let pf = |ok: bool| if ok || ef { "pass" } else { "fail" };
    if r.timeout {
        return res("timeout", first_line(&r.err, None));
    }
    if is_crash(r.rc, &r.err) {
        let d = first_line(&r.err, Some(PANIC));
        return res("crash", if d.is_empty() { format!("rc={}", rc_str(r.rc)) } else { d });
    }
    if r.rc != Some(0) {
        let tail = &r.out[r.out.len().saturating_sub(400)..];
        let mut msg = first_line(&r.err, None);
        if msg.is_empty() {
            msg = first_line(tail, None);
        }
        return res(pf(false), format!("{}rc={}: {msg}", if ef { "EF " } else { "" }, rc_str(r.rc)));
    }
    match &t.gold {
        Some(g) => {
            let want = std::fs::read(ivtest.join("gold").join(format!("{g}-vvp-stdout.gold"))).unwrap_or_default();
            if r.out == want {
                res("pass", "")
            } else {
                res(pf(false), format!("{} | stderr: {}", diff_line(&r.out, &want), first_line(&r.err, None)))
            }
        }
        None => {
            let out = text::latin1(&r.out);
            if text::splitlines(&out).contains(&"PASSED") {
                res("pass", "")
            } else {
                res(
                    pf(false),
                    format!("no PASSED | stdout: {} | stderr: {}", first_line(&r.out, None), first_line(&r.err, None)),
                )
            }
        }
    }
}

struct Opts {
    ivtest: Option<String>,
    csv: String,
    talos: String,
    iverilog: bool,
    lists: Vec<String>,
    jobs: usize,
    timeout: u64,
    filter: Option<String>,
}

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let default_talos = std::env::var("TALOS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::util::repo_root().join("target/release/talos").to_string_lossy().into_owned());
    let mut o = Opts {
        ivtest: std::env::var("IVTEST").ok().filter(|s| !s.is_empty()),
        csv: "ivtest.csv".into(),
        talos: default_talos,
        iverilog: false,
        lists: Vec::new(),
        jobs: crate::util::nproc(),
        timeout: 20,
        filter: None,
    };
    let mut it = extlib::Args::new(args);
    let mut positional = false;
    while let Some(a) = it.next() {
        let (k, inline) = extlib::split_opt(a);
        match k {
            "-h" | "--help" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            "-o" | "--csv" => o.csv = it.value(k, inline)?.into(),
            "--talos" => o.talos = it.value(k, inline)?.into(),
            "--iverilog" => o.iverilog = true,
            "--list" => o.lists.push(it.value(k, inline)?.into()),
            "-j" | "--jobs" => o.jobs = extlib::int_arg(k, it.value(k, inline)?)?.max(1) as usize,
            "--timeout" => o.timeout = extlib::int_arg(k, it.value(k, inline)?)?,
            "--filter" => o.filter = Some(it.value(k, inline)?.into()),
            _ if a.starts_with('-') && a.len() > 1 => return Err(format!("unrecognized arguments: {a}")),
            _ if !positional => {
                positional = true;
                o.ivtest = Some(a.into());
            }
            _ => return Err(format!("unrecognized arguments: {a}")),
        }
    }
    if o.lists.is_empty() {
        o.lists.push("regress-vvp.list".into());
    }
    Ok(o)
}

pub fn main(args: &[String]) -> i32 {
    let o = match parse_args(args) {
        Ok(o) => o,
        Err(e) => {
            eprint!("{HELP}");
            eprintln!("xtask ivtest: error: {e}");
            return 2;
        }
    };
    let Some(iv) = o.ivtest.as_deref().filter(|d| Path::new(d).is_dir()) else {
        eprint!("{HELP}");
        eprintln!("xtask ivtest: error: give the ivtest directory (argument or IVTEST)");
        return 2;
    };
    let filter = match o.filter.as_deref().map(Regex::new).transpose() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("xtask ivtest: error: --filter: {e}");
            return 2;
        }
    };
    let ivtest: PathBuf = extlib::abspath(Path::new(iv));
    let talos = extlib::abspath(Path::new(&o.talos)).to_string_lossy().into_owned();
    let mut tests = match load_tests(&ivtest, &o.lists) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("xtask ivtest: {e}");
            return 1;
        }
    };
    if let Some(f) = &filter {
        tests.retain(|t| f.is_match(&t.name));
    }
    let results = extlib::par_map(&tests, o.jobs, |t| run_test(t, &ivtest, &talos, o.iverilog, o.timeout));
    let rows: Vec<Vec<String>> = tests
        .iter()
        .zip(&results)
        .map(|(t, r)| {
            let cat = if matches!(r.result, "pass" | "skip") { "" } else { categorize(r.result, &r.detail) };
            vec![
                t.name.clone(),
                t.typ.clone(),
                t.args.join(" "),
                r.result.into(),
                cat.into(),
                r.detail.clone(),
            ]
        })
        .collect();
    let head = ["test", "type", "flags", "result", "category", "detail"];
    if let Err(e) = std::fs::write(&o.csv, extlib::csv_text(&head, &rows)) {
        eprintln!("xtask ivtest: cannot write {}: {e}", o.csv);
        return 1;
    }
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for r in &results {
        match counts.iter_mut().find(|c| c.0 == r.result) {
            Some(c) => c.1 += 1,
            None => counts.push((r.result, 1)),
        }
    }
    counts.sort();
    let ran: usize = counts.iter().filter(|c| c.0 != "skip").map(|c| c.1).sum();
    let parts: Vec<String> = counts.iter().map(|(k, v)| format!("{k} {v}")).collect();
    println!("total {}: {}", results.len(), parts.join(", "));
    if ran > 0 {
        let pass = counts.iter().find(|c| c.0 == "pass").map_or(0, |c| c.1);
        println!("pass rate (of {ran} run): {:.1}%", 100.0 * pass as f64 / ran as f64);
    }
    println!("csv: {}", o.csv);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        let a: Vec<String> = ["-g2012", "-s", "top", "-S", "-pfoo", "-u", "-DX"].iter().map(|s| s.to_string()).collect();
        assert_eq!(map_flags(&a), vec!["-g2012", "-s", "top", "-DX"]);
        assert_eq!(diff_line(b"a\nb\n", b"a\nc\n"), "line 2: got 'b' want 'c'");
        assert_eq!(diff_line(b"a\n", b"a\nc\n"), "line 2: got '<EOF>' want 'c'");
        assert_eq!(categorize("fail", "rc=1: error: expected ;, got x"), "parse error");
        assert_eq!(categorize("fail", "no PASSED | stdout: FAILED"), "wrong result (self-check printed FAILED)");
        assert!(is_crash(Some(-11), b""));
        assert!(is_crash(Some(1), b"thread 'main' panicked at x"));
    }
}
