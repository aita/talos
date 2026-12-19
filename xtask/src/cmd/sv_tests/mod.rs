//! `cargo xtask sv-tests`: run the CHIPS Alliance sv-tests suite against
//! Talos (measurement only).
//!
//! The sv-tests checkout is NOT vendored; pass its path as the first
//! argument or via the SV_TESTS environment variable. The semantics mirror
//! sv-tests' tools/runner and its Icarus/Verilator runners:
//!
//!  * Metadata is read from the `:key: value` header lines of each test.
//!  * Mode selection (first match wins): simulation, elaboration, parsing,
//!    preprocessing. simulation -> `talos run`; elaboration/parsing ->
//!    `talos check`; preprocessing -> `talos preprocess`.
//!  * A test passes when (tool failed) == should_fail and the tool did not
//!    crash. For simulation tests that must not fail, the output is also
//!    scanned for `:assert: <python expr>` lines, all of which must be true
//!    (sv-tests' logparser.parseLog; see pyexpr.rs).
//!  * Timeouts and crashes (panics, signals) always count as failures, even
//!    for should_fail tests (stricter than sv-tests).
//!  * `simvariants` run the simulation once per variant with +VARIANT.
//!
//! Skipped (reported separately): tests whose :compatible-runners: lacks
//! "all", tests without a source file Talos reads (.v/.sv/.vh/.svh), and
//! the "generated" tests (not in a plain checkout; --tests-dir includes a
//! generated tree).
//!
//! Output: a CSV (one row per test) and a summary on stdout.

mod pyexpr;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::extlib::{self, json, proc, regex::Regex, text};

const HELP: &str = "\
usage: cargo xtask sv-tests [SV_TESTS] [OPTIONS]

Run the CHIPS Alliance sv-tests suite against Talos and write one CSV row
per test (test,name,chapter,tags,type,mode,should_fail,result,kind,
seconds,detail) plus a summary.

  SV_TESTS          sv-tests checkout (default: $SV_TESTS)
  --talos BIN       talos binary (default target/release/talos)
  --csv FILE        CSV output (default sv_tests_results.csv)
  --timeout S       per-run timeout in seconds (default 20)
  --uvm-timeout S   timeout for tests tagged 'uvm' (default 60)
  -j, --jobs N      parallel runs (default: number of CPUs)
  --tests-dir D     tests directory (default SV_TESTS/tests)
  --filter REGEX    only tests whose path matches (Python re.search syntax)
";

const PARAMS: [&str; 15] = [
    "name",
    "tags",
    "description",
    "files",
    "incdirs",
    "top_module",
    "timeout",
    "type",
    "should_fail",
    "should_fail_because",
    "defines",
    "compatible-runners",
    "unsynthesizable",
    "results_group",
    "simvariants",
];
const ALLOWED_EXT: [&str; 4] = [".v", ".sv", ".vh", ".svh"];
const MODES: [&str; 5] = ["simulation", "simulation_without_run", "elaboration", "parsing", "preprocessing"];
const COLS: [&str; 11] = [
    "test", "name", "chapter", "tags", "type", "mode", "should_fail", "result", "kind", "seconds", "detail",
];

struct Lib {
    files: Vec<String>,
    incdirs: Vec<String>,
}

struct Ctx {
    tests: PathBuf,
    libs: BTreeMap<String, Lib>,
    talos: PathBuf,
    third_party: PathBuf,
    timeout: u64,
    uvm_timeout: u64,
    tmp: PathBuf,
}

/// the header metadata of a test file (`:key: value` lines)
fn parse_meta(path: &str) -> BTreeMap<String, String> {
    let mut meta = BTreeMap::new();
    let src = text::read_text(Path::new(path)).unwrap_or_default();
    for line in src.split_inclusive('\n') {
        // ^:([a-zA-Z_-]+):\s*(.+)
        let Some(rest) = line.strip_prefix(':') else {
            continue;
        };
        let klen = rest
            .find(|c: char| !(c.is_ascii_alphabetic() || c == '_' || c == '-'))
            .unwrap_or(rest.len());
        if klen == 0 || !rest[klen..].starts_with(':') {
            continue;
        }
        let key = rest[..klen].to_ascii_lowercase();
        let after = &rest[klen + 1..];
        let body = after.strip_suffix('\n').unwrap_or(after);
        if body.is_empty() {
            continue;
        }
        // \s* is greedy but must leave at least one character for (.+)
        let ws = body.len() - body.trim_start_matches(text::is_space).len();
        let value = if ws == body.len() {
            let last = body.chars().next_back().unwrap();
            &body[body.len() - last.len_utf8()..]
        } else {
            &body[ws..]
        };
        // runner_.*_flags$
        let runner_flags = key.starts_with("runner_") && key.ends_with("_flags") && key.len() >= 13;
        if PARAMS.contains(&key.as_str()) || runner_flags {
            meta.insert(key, value.to_string());
        }
    }
    let mut def = |k: &str, v: String| {
        meta.entry(k.to_string()).or_insert(v);
    };
    def("name", path.into());
    def("files", path.into());
    def("top_module", String::new());
    def("timeout", "30".into());
    def("type", "parsing elaboration".into());
    let sf = if meta.contains_key("should_fail_because") { "1" } else { "0" };
    meta.entry("should_fail".into()).or_insert(sf.into());
    if meta["should_fail"] == "0" && meta.get("should_fail_because").is_some_and(|s| !s.is_empty()) {
        meta.insert("should_fail".into(), "1".into());
    }
    for k in ["defines", "tags", "simvariants"] {
        meta.entry(k.into()).or_default();
    }
    meta.entry("compatible-runners".into()).or_insert("all".into());
    meta
}

fn chapter_of(rel: &str, tags: &str) -> String {
    for t in text::split_ws(tags) {
        // ^(\d+)(\.\d+)*$
        let ok = t.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        if ok {
            return t.split('.').next().unwrap().to_string();
        }
    }
    let d = rel.split('/').next().unwrap_or("");
    d.strip_prefix("chapter-").unwrap_or(d).to_string()
}

/// the first `:word:` of a line: (word, the rest of the line)
fn tag_of(line: &str) -> Option<(&str, &str)> {
    for (i, _) in line.match_indices(':') {
        let rest = &line[i + 1..];
        let n = rest.find(|c: char| !c.is_ascii_lowercase()).unwrap_or(rest.len());
        if n > 0 && rest[n..].starts_with(':') {
            let tail = &rest[n + 1..];
            let tail = &tail[..tail.find('\n').unwrap_or(tail.len())];
            return Some((&rest[..n], tail));
        }
    }
    None
}

/// sv-tests logparser.parseLog: every ':assert: expr' must be true
fn parse_log(out: &str) -> bool {
    let mut ok = true;
    for line in out.split('\n') {
        if let Some(("assert", expr)) = tag_of(text::strip(line)) {
            if pyexpr::truth(expr) != Some(true) {
                ok = false;
            }
        }
    }
    ok
}

fn has_error_word(l: &str) -> bool {
    let l = l.to_lowercase();
    ["error", "fatal", "unsupported", "not supported", "cannot", "unexpected"]
        .iter()
        .any(|w| l.contains(w))
}

fn first_error(c: &Ctx, out: &str) -> String {
    let out = out.replace(&format!("{}/", c.tests.display()), "");
    let lines: Vec<&str> = text::splitlines(&out)
        .into_iter()
        .map(text::strip)
        .filter(|l| !l.is_empty())
        .collect();
    let pick = lines
        .iter()
        .find(|l| l.contains("panicked at"))
        .or_else(|| lines.iter().find(|l| has_error_word(l)))
        .or(lines.first());
    pick.map(|l| text::prefix(l, 200).to_string()).unwrap_or_default()
}

enum State {
    Done,
    Crash,
    Timeout,
}

fn run_cmd(cmd: &[String], timeout: u64, cwd: &Path) -> (State, Option<i32>, String) {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]).current_dir(cwd);
    let o = match proc::run(&mut c, Duration::from_secs(timeout), true) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("sv-tests: cannot run {}: {e}", cmd[0]);
            std::process::exit(1);
        }
    };
    let out = text::utf8_ignore(&o.stdout);
    match o.rc {
        None => (State::Timeout, None, out),
        Some(rc) if out.contains("panicked at") || rc == 101 || rc < 0 || rc >= 126 => (State::Crash, Some(rc), out),
        Some(rc) => (State::Done, Some(rc), out),
    }
}

type Row = BTreeMap<&'static str, String>;

fn join(base: &Path, p: &str) -> String {
    if p.starts_with('/') {
        p.to_string()
    } else {
        let b = base.to_string_lossy();
        if b.ends_with('/') || b.is_empty() {
            format!("{b}{p}")
        } else {
            format!("{b}/{p}")
        }
    }
}

fn dirname(p: &str) -> &str {
    match p.rfind('/') {
        Some(0) => "/",
        Some(i) => p[..i].trim_end_matches('/'),
        None => "",
    }
}

fn run_one(c: &Ctx, rel: &str) -> Row {
    let path = join(&c.tests, rel);
    let meta = parse_meta(&path);
    let tags = meta["tags"].clone();
    let tag_list = text::split_ws(&tags);
    let mut row: Row = BTreeMap::new();
    for (k, v) in [
        ("test", rel.to_string()),
        ("name", meta["name"].clone()),
        ("chapter", chapter_of(rel, &tags)),
        ("tags", tags.clone()),
        ("type", meta["type"].clone()),
        ("mode", String::new()),
        ("should_fail", meta["should_fail"].clone()),
        ("result", String::new()),
        ("kind", String::new()),
        ("seconds", "0".into()),
        ("detail", String::new()),
    ] {
        row.insert(k, v);
    }
    let skip = |mut row: Row, kind: &str| {
        row.insert("result", "skip".into());
        row.insert("kind", kind.into());
        row
    };
    let runners = text::split_ws(&meta["compatible-runners"]);
    if !runners.is_empty() && !runners.contains(&"all") {
        return skip(row, "tool-specific test (compatible-runners)");
    }
    let feats = text::split_ws(&meta["type"]);
    let Some(mut mode) = MODES.iter().copied().find(|m| feats.contains(m)) else {
        return skip(row, "no supported test type");
    };
    if mode == "simulation_without_run" {
        mode = "elaboration";
    }
    row.insert("mode", mode.into());

    let mut files: Vec<String> = text::split_ws(&meta["files"]).iter().map(|f| join(&c.tests, f)).collect();
    let mut incdirs: Vec<String> = match meta.get("incdirs") {
        Some(d) => text::split_ws(d).iter().map(|d| join(&c.tests, d)).collect(),
        None => vec![dirname(&path).to_string()],
    };
    // library tags (UVM): prepend third-party files / include dirs
    for tag in &tag_list {
        if let Some(lib) = c.libs.get(*tag) {
            let mut f: Vec<String> = lib.files.iter().map(|p| join(&c.third_party, p)).collect();
            f.append(&mut files);
            files = f;
            let mut d: Vec<String> = lib.incdirs.iter().map(|p| join(&c.third_party, p)).collect();
            d.append(&mut incdirs);
            incdirs = d;
            if files.first().is_none_or(|f| !Path::new(f).exists()) {
                return skip(row, &format!("third-party library missing: {tag}"));
            }
        }
    }
    files.retain(|f| ALLOWED_EXT.contains(&extlib::extension(f)));
    if files.is_empty() {
        return skip(row, "no Verilog/SV source files");
    }

    let mut args: Vec<String> = Vec::new();
    for d in &incdirs {
        args.extend(["-I".into(), d.clone()]);
    }
    for d in text::split_ws(&meta["defines"]) {
        args.extend(["-D".into(), d.into()]);
    }
    let uvm = tag_list.contains(&"uvm");
    if uvm {
        // same as the sv-tests Verilator runner: no UVM DPI (no C library)
        args.extend(["-D".into(), "UVM_NO_DPI".into()]);
    }
    if !meta["top_module"].is_empty() && mode != "preprocessing" {
        args.extend(["-s".into(), meta["top_module"].clone()]);
    }
    let sub = match mode {
        "simulation" => "run",
        "preprocessing" => "preprocess",
        _ => "check",
    };
    let variants: Vec<&str> = if mode == "simulation" { text::split_ws(&meta["simvariants"]) } else { vec![] };
    let runs: Vec<Vec<String>> = if variants.is_empty() {
        vec![vec![]]
    } else {
        variants.iter().map(|v| vec![format!("+{v}")]).collect()
    };

    let tmo = if uvm { c.uvm_timeout } else { c.timeout };
    let t0 = Instant::now();
    let mut state = State::Done;
    let mut all_out = Vec::new();
    let mut tool_failed = false;
    let mut sim_ok = true;
    for extra in runs {
        let mut cmd = vec![c.talos.to_string_lossy().into_owned(), sub.to_string()];
        cmd.extend(args.iter().cloned());
        cmd.extend(files.iter().cloned());
        cmd.extend(extra);
        let (st, rc, o) = run_cmd(&cmd, tmo, &c.tmp);
        let stop = !matches!(st, State::Done);
        if !stop {
            if rc != Some(0) {
                tool_failed = true;
            } else if mode == "simulation" && !parse_log(&o) {
                sim_ok = false;
            }
        }
        all_out.push(o);
        if stop {
            state = st;
            break;
        }
    }
    let out = all_out.join("\n");
    row.insert("seconds", format!("{:.2}", t0.elapsed().as_secs_f64()));
    let should_fail = meta["should_fail"] == "1";
    row.insert("detail", first_error(c, &out));
    let mut set = |r: &str, k: &str| {
        row.insert("result", r.into());
        row.insert("kind", k.into());
    };
    match state {
        State::Timeout => set("timeout", "timeout"),
        State::Crash => set("crash", "panic/crash"),
        State::Done if tool_failed != should_fail => set(
            "fail",
            if should_fail { "accepted invalid code" } else { "rejected valid code" },
        ),
        State::Done if !should_fail && !sim_ok => {
            set("fail", "simulation :assert: failed");
            let d = text::splitlines(&out)
                .into_iter()
                .find(|l| l.contains(":assert:") && !parse_log(l))
                .map(text::strip)
                .unwrap_or("assert failed");
            row.insert("detail", text::prefix(d, 200).to_string());
        }
        State::Done => {
            set("pass", "");
            if should_fail {
                row.insert("detail", String::new());
            }
        }
    }
    row
}

fn load_libs(path: &Path) -> Result<BTreeMap<String, Lib>, String> {
    let mut libs = BTreeMap::new();
    if !path.exists() {
        return Ok(libs);
    }
    let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v = json::parse(&t).map_err(|e| format!("{}: {e}", path.display()))?;
    if let json::Value::Obj(entries) = v {
        for (k, l) in entries {
            let files = l.get("files").map(|x| x.strs()).unwrap_or_default();
            let incdirs = l.get("incdirs").map(|x| x.strs()).unwrap_or_default();
            libs.insert(k, Lib { files, incdirs });
        }
    }
    Ok(libs)
}

/// the .sv and .v files below `dir`, relative to it (symbolic links to
/// directories are not followed, like os.walk)
fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        let Ok(ft) = e.file_type() else { continue };
        let is_dir = if ft.is_symlink() { e.path().is_dir() } else { ft.is_dir() };
        if is_dir {
            if !ft.is_symlink() {
                walk(&e.path(), &r, out);
            }
        } else if matches!(extlib::extension(&name), ".sv" | ".v") {
            out.push(r);
        }
    }
}

struct Opts {
    sv_tests: Option<String>,
    talos: String,
    csv: String,
    timeout: u64,
    uvm_timeout: u64,
    jobs: usize,
    tests_dir: Option<String>,
    filter: Option<String>,
}

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        sv_tests: std::env::var("SV_TESTS").ok().filter(|s| !s.is_empty()),
        talos: crate::util::repo_root().join("target/release/talos").to_string_lossy().into_owned(),
        csv: "sv_tests_results.csv".into(),
        timeout: 20,
        uvm_timeout: 60,
        jobs: crate::util::nproc(),
        tests_dir: None,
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
            "--talos" => o.talos = it.value(k, inline)?.into(),
            "--csv" | "-o" => o.csv = it.value(k, inline)?.into(),
            "--timeout" => o.timeout = extlib::int_arg(k, it.value(k, inline)?)?,
            "--uvm-timeout" => o.uvm_timeout = extlib::int_arg(k, it.value(k, inline)?)?,
            "-j" | "--jobs" => o.jobs = extlib::int_arg(k, it.value(k, inline)?)?.max(1) as usize,
            "--tests-dir" => o.tests_dir = Some(it.value(k, inline)?.into()),
            "--filter" => o.filter = Some(it.value(k, inline)?.into()),
            _ if a.starts_with('-') && a.len() > 1 => return Err(format!("unrecognized arguments: {a}")),
            _ if !positional => {
                positional = true;
                o.sv_tests = Some(a.into());
            }
            _ => return Err(format!("unrecognized arguments: {a}")),
        }
    }
    Ok(o)
}

pub fn main(args: &[String]) -> i32 {
    let o = match parse_args(args) {
        Ok(o) => o,
        Err(e) => {
            eprint!("{HELP}");
            eprintln!("xtask sv-tests: error: {e}");
            return 2;
        }
    };
    let Some(sv) = o.sv_tests.as_deref() else {
        eprint!("{HELP}");
        eprintln!("xtask sv-tests: error: give the sv-tests path or set SV_TESTS");
        return 2;
    };
    let filter = match o.filter.as_deref().map(Regex::new).transpose() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("xtask sv-tests: error: --filter: {e}");
            return 2;
        }
    };
    let root = extlib::abspath(Path::new(sv));
    let tests = extlib::abspath(&o.tests_dir.as_deref().map(PathBuf::from).unwrap_or_else(|| root.join("tests")));
    let libs = match load_libs(&root.join("conf/runners/libs.json")) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("xtask sv-tests: {e}");
            return 1;
        }
    };
    let tmp = match extlib::make_temp_dir("svtests-") {
        Ok(t) => t,
        Err(e) => {
            eprintln!("xtask sv-tests: cannot create a temporary directory: {e}");
            return 1;
        }
    };
    let c = Ctx {
        tests: tests.clone(),
        libs,
        talos: extlib::abspath(Path::new(&o.talos)),
        third_party: root.join("third_party"),
        timeout: o.timeout,
        uvm_timeout: o.uvm_timeout,
        tmp: tmp.clone(),
    };
    let mut rels = Vec::new();
    walk(&tests, "", &mut rels);
    rels.sort();
    if let Some(f) = &filter {
        rels.retain(|r| f.is_match(r));
    }
    let rows = extlib::par_map(&rels, o.jobs, |r| run_one(&c, r));
    let _ = std::fs::remove_dir_all(&tmp);
    let table: Vec<Vec<&str>> = rows.iter().map(|r| COLS.iter().map(|k| r[k].as_str()).collect()).collect();
    if let Err(e) = std::fs::write(&o.csv, extlib::csv_text(&COLS, &table)) {
        eprintln!("xtask sv-tests: cannot write {}: {e}", o.csv);
        return 1;
    }
    summary(&rows);
    0
}

fn summary(rows: &[Row]) {
    let cnt = |r: &str| rows.iter().filter(|x| x["result"] == r).count();
    let ran = rows.len() - cnt("skip");
    println!(
        "total={} ran={} pass={} fail={} timeout={} crash={} skipped={}",
        rows.len(),
        ran,
        cnt("pass"),
        cnt("fail"),
        cnt("timeout"),
        cnt("crash"),
        cnt("skip")
    );
    if ran > 0 {
        println!("pass rate (of ran): {:.1}%", 100.0 * cnt("pass") as f64 / ran as f64);
    }
    println!("\nskipped by reason:");
    for (k, v) in extlib::most_common(rows.iter().filter(|r| r["result"] == "skip").map(|r| r["kind"].as_str())) {
        println!("  {v:5}  {k}");
    }
    println!("\nper chapter:");
    let mut ch: Vec<(&str, usize, usize)> = Vec::new();
    for r in rows.iter().filter(|r| r["result"] != "skip") {
        let c = r["chapter"].as_str();
        let i = match ch.iter().position(|e| e.0 == c) {
            Some(i) => i,
            None => {
                ch.push((c, 0, 0));
                ch.len() - 1
            }
        };
        ch[i].1 += 1;
        if r["result"] == "pass" {
            ch[i].2 += 1;
        }
    }
    let key = |s: &str| match s.parse::<u64>() {
        Ok(n) if s.chars().all(|c| c.is_ascii_digit()) => (0, n, String::new()),
        _ => (1, 0, s.to_string()),
    };
    ch.sort_by_key(|e| key(e.0));
    println!("  {:<14} {:>5} {:>5} {:>5}  rate", "chapter", "ran", "pass", "fail+");
    for (k, n, p) in ch {
        println!("  {k:<14} {n:5} {p:5} {:5}  {:.1}%", n - p, 100.0 * p as f64 / n as f64);
    }
    println!("\nfailure kinds:");
    for (k, v) in extlib::most_common(
        rows.iter()
            .filter(|r| matches!(r["result"].as_str(), "fail" | "timeout" | "crash"))
            .map(|r| r["kind"].as_str()),
    ) {
        println!("  {v:5}  {k}");
    }
    println!("\ncrashes:");
    for r in rows.iter().filter(|r| r["result"] == "crash") {
        println!("  {}: {}", r["test"], r["detail"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_log() {
        assert_eq!(chapter_of("chapter-5/x.sv", "5.6.4 foo"), "5");
        assert_eq!(chapter_of("chapter-5/x.sv", "foo"), "5");
        assert_eq!(chapter_of("generic/x.sv", ""), "generic");
        assert_eq!(tag_of("x 0: a :assert: (1 == 1)"), Some(("assert", " (1 == 1)")));
        assert!(parse_log("foo\n:assert: (1 == 1)\n  :assert: ('a' == 'a')  \n"));
        assert!(!parse_log(":assert: (1 == 2)\n"));
        assert!(!parse_log(":assert: (x == 2)\n"));
        assert_eq!(dirname("/a/b/c.sv"), "/a/b");
    }
}
