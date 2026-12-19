//! talos: command-line driver.

mod ast;
mod cont;
mod dist;
mod cover;
mod dpi;
mod elab;
mod eval;
mod fmt;
mod gc;
mod heap;
mod ir;
mod jit;
mod lexer;
mod obj;
mod rand;
mod parser;
mod scan;
mod sim;
mod specify;
mod switch;
mod sva;
mod value;
mod vpi;

use std::path::PathBuf;
use std::rc::Rc;

const USAGE: &str = "talos - a SystemVerilog simulator

usage:
  talos run [options] files...     elaborate and simulate
  talos check [options] files...   parse and elaborate only
  talos cov merge [-o OUT] DB...  merge functional coverage databases
                                   (printed to stdout without -o)
  talos cov report DB...           coverage report of (merged) databases
  talos version

options:
  --top NAME, -s NAME top-level module (repeatable; default: all
                      uninstantiated modules)
  --max-time T        stop after simulation time T
  -D NAME[=VAL]       define a macro (also +define+NAME[=VAL]...)
  -I DIR              include directory (also +incdir+DIR...)
  -f FILE, -c FILE    read options and files from a command file
  -y DIR              library directory searched for undefined modules
  -Y EXT              library file extension (default .v and .sv; also
                      +libext+EXT...)
  -v FILE, -l FILE    library file
  +ARG                plusarg visible to $test$plusargs / $value$plusargs
  --seed N            random seed (same as +ntb_random_seed=N)
  --stats             print kernel statistics and an assertion summary to stderr
  --jit               compile static processes to native code (same 4-state
                      results as the interpreter)
  --two-state         with --jit: 2-state simulation, faster (x/z initial
                      values and x/z written by compiled code become 0,
                      like Verilator)
  --jit-report        with --jit: list what was compiled and why not
  -g*, -W*, -o FILE   accepted for iverilog compatibility and ignored
  --specify, -gspecify  enable specify blocks: module path delays, timing
                      checks and $sdf_annotate (ignored otherwise, as in
                      iverilog)
  --fst               write $dumpfile waveforms in the FST format (also
                      chosen by a .fst file name)
  --coverage          print a functional coverage report at the end
  --coverage-db FILE  save the functional coverage database to FILE at the
                      end (as $set_coverage_db_name does)
  --coverage-report F write the functional coverage report to file F
  -M DIR              directory searched for VPI modules (like vvp)
  -m MODULE           load VPI module MODULE (MODULE, MODULE.vpi, .so or .vpl
                      in the -M directories or the current directory)
  --vpi PATH[:ENTRY]  load the VPI module at PATH; call ENTRY instead of
                      vlog_startup_routines if given
  -sv_lib NAME        load the DPI-C library NAME (NAME, NAME.so or libNAME.so
                      in the -sv_root directories or the current directory)
  --sv-lib PATH       load the DPI-C shared library at PATH
  -sv_root DIR        directory searched for -sv_lib libraries
  -sv_liblist FILE    load the DPI-C libraries listed in FILE
  --dpi-header FILE   write the C prototypes of the design's DPI imports and
                      exports to FILE (also -dpiheader FILE)
  -P NAME=VALUE       override a parameter of the top-level module(s)
                      (also -P top.NAME=VALUE)
  --timescale U/P     default time unit / precision of modules without
                      `timescale (also +timescale+U/P)
";

struct Opts {
    top: Option<String>,
    max_time: Option<u64>,
    defines: Vec<(String, String)>,
    incdirs: Vec<PathBuf>,
    plusargs: Vec<String>,
    files: Vec<PathBuf>,
    libdirs: Vec<PathBuf>,
    libexts: Vec<String>,
    libfiles: Vec<PathBuf>,
    stats: bool,
    jit: bool,
    jit_report: bool,
    coverage: bool,
    coverage_file: Option<String>,
    two_state: bool,
    vpi_dirs: Vec<PathBuf>,
    /// VPI modules: name or path, optional entry point
    vpi_mods: Vec<(String, Option<String>)>,
    timescale: Option<(i32, i32)>,
    /// parameter overrides of the top-level modules (-P)
    params: Vec<(String, String)>,
    fst: bool,
    coverage_db: Option<String>,
    specify: bool,
    /// DPI-C libraries: (name or path, found by -sv_root search)
    sv_libs: Vec<(String, bool)>,
    sv_roots: Vec<PathBuf>,
    dpi_header: Option<String>,
}

/// parse "1ns/1ps"
fn parse_timescale(s: &str) -> Result<(i32, i32), String> {
    let mut it = s.splitn(2, '/');
    let u = it.next().and_then(lexer::time_exp);
    let p = it.next().and_then(lexer::time_exp);
    match (u, p) {
        (Some(u), Some(p)) if p <= u => Ok((u, p)),
        _ => Err(format!("bad timescale {}", s)),
    }
}

/// expand $(VAR) / ${VAR} from the environment
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' && i + 1 < b.len() && (b[i + 1] == b'(' || b[i + 1] == b'{') {
            let close = if b[i + 1] == b'(' { ')' } else { '}' };
            if let Some(e) = s[i + 2..].find(close) {
                let name = &s[i + 2..i + 2 + e];
                out.push_str(&std::env::var(name).unwrap_or_default());
                i += e + 3;
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// the arguments of a command file: whitespace separated, // and # comments
fn read_cmdfile(path: &str) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path, e))?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = match line.find("//") {
            Some(p) => &line[..p],
            None => line,
        };
        let line = if line.trim_start().starts_with('#') { "" } else { line };
        for w in line.split_whitespace() {
            out.push(expand_env(w));
        }
    }
    Ok(out)
}

fn parse_opts(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        top: None,
        max_time: None,
        defines: vec![],
        incdirs: vec![],
        plusargs: vec![],
        files: vec![],
        libdirs: vec![],
        libexts: vec![],
        libfiles: vec![],
        stats: false,
        jit: false,
        jit_report: false,
        coverage: false,
        coverage_file: None,
        two_state: false,
        vpi_dirs: vec![],
        vpi_mods: vec![],
        timescale: None,
        params: vec![],
        fst: false,
        coverage_db: None,
        specify: false,
        sv_libs: vec![],
        sv_roots: vec![],
        dpi_header: None,
    };
    let mut args: Vec<String> = args.to_vec();
    let mut i = 0;
    let mut depth = 0;
    while i < args.len() {
        let a = args[i].clone();
        let mut next = || -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{} needs a value", a))
        };
        let mut add_top = |o: &mut Opts, t: String| {
            o.top = Some(match &o.top {
                Some(p) => format!("{},{}", p, t),
                None => t,
            })
        };
        if a == "-sv_lib" || a == "--sv_lib" {
            let l = next()?;
            o.sv_libs.push((l, true));
        } else if let Some(l) = a.strip_prefix("-sv_lib=").or_else(|| a.strip_prefix("--sv-lib=")) {
            o.sv_libs.push((l.to_string(), true));
        } else if a == "--sv-lib" {
            let l = next()?;
            o.sv_libs.push((l, false));
        } else if a == "-sv_root" || a == "--sv-root" {
            o.sv_roots.push(PathBuf::from(next()?));
        } else if a == "-sv_liblist" {
            // a bootstrap file: library names, one per line (#! lines are comments)
            let f = next()?;
            let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {}", f, e))?;
            for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                o.sv_libs.push((l.to_string(), true));
            }
        } else if a == "--dpi-header" || a == "-dpiheader" {
            o.dpi_header = Some(next()?);
        } else if a == "--top" || a == "-s" {
            let t = next()?;
            add_top(&mut o, t);
        } else if let Some(t) = a.strip_prefix("-s").filter(|t| !t.is_empty()) {
            add_top(&mut o, t.to_string());
        } else if a == "--max-time" {
            o.max_time = Some(next()?.parse().map_err(|_| "bad --max-time")?);
        } else if a == "--jit" {
            o.jit = true;
        } else if a == "--jit-report" {
            o.jit = true;
            o.jit_report = true;
        } else if a == "--coverage" {
            o.coverage = true;
        } else if a == "--coverage-db" {
            o.coverage_db = Some(next()?);
        } else if a == "--coverage-report" {
            o.coverage_file = Some(next()?);
        } else if a == "--specify" || a == "-gspecify" {
            o.specify = true;
        } else if a == "--fst" || a == "-fst" {
            o.fst = true;
        } else if a == "--two-state" {
            o.two_state = true;
        } else if a == "--seed" {
            let v: u64 = next()?.parse().map_err(|_| "bad --seed")?;
            o.plusargs.push(format!("ntb_random_seed={}", v));
        } else if a == "--stats" {
            o.stats = true;
        } else if a == "-f" || a == "-c" || a == "-F" {
            let f = next()?;
            depth += 1;
            if depth > 64 {
                return Err("command files nested too deeply".into());
            }
            let more = read_cmdfile(&f)?;
            // splice the command file's arguments in place
            args.splice(i + 1..i + 1, more);
        } else if let Some(d) = a.strip_prefix("-D") {
            let d = if d.is_empty() { next()? } else { d.to_string() };
            let mut it = d.splitn(2, '=');
            o.defines.push((it.next().unwrap().to_string(), it.next().unwrap_or("1").to_string()));
        } else if let Some(d) = a.strip_prefix("-I") {
            let d = if d.is_empty() { next()? } else { d.to_string() };
            o.incdirs.push(PathBuf::from(d));
        } else if let Some(d) = a.strip_prefix("-y") {
            let d = if d.is_empty() { next()? } else { d.to_string() };
            o.libdirs.push(PathBuf::from(d));
        } else if let Some(d) = a.strip_prefix("-Y") {
            let d = if d.is_empty() { next()? } else { d.to_string() };
            o.libexts.push(d);
        } else if let Some(d) = a.strip_prefix("-v").or_else(|| a.strip_prefix("-l")) {
            let d = if d.is_empty() { next()? } else { d.to_string() };
            o.libfiles.push(PathBuf::from(d));
        } else if a == "-M" || (a.starts_with("-M") && a.len() > 2 && !a.starts_with("-Mall")) {
            let d = if a == "-M" { next()? } else { a[2..].to_string() };
            o.vpi_dirs.push(PathBuf::from(d));
        } else if a == "-m" || (a.starts_with("-m") && a.len() > 2) {
            let m = if a == "-m" { next()? } else { a[2..].to_string() };
            o.vpi_mods.push((m, None));
        } else if a == "--vpi" {
            let m = next()?;
            // PATH:ENTRY (the entry point is a C identifier)
            match m.rsplit_once(':') {
                Some((p, e)) if !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !e.chars().next().unwrap().is_ascii_digit() => o.vpi_mods.push((p.to_string(), Some(e.to_string()))),
                _ => o.vpi_mods.push((m, None)),
            }
        } else if let Some(p) = a.strip_prefix("-P") {
            let p = if p.is_empty() { next()? } else { p.to_string() };
            match p.split_once('=') {
                Some((n, v)) => o.params.push((n.to_string(), v.to_string())),
                None => return Err(format!("-P needs NAME=VALUE, got {}", p)),
            }
        } else if a == "--timescale" {
            o.timescale = Some(parse_timescale(&next()?)?);
        } else if let Some(t) = a.strip_prefix("+timescale+") {
            o.timescale = Some(parse_timescale(t)?);
        } else if a == "-o" || a == "-T" || a == "-p" || a == "-N" {
            next()?;
        } else if a.starts_with("-g") || a.starts_with("-W") || a == "-E" || a == "-V" || a == "-i" || a == "-u" {
            // iverilog code generation / warning options: ignored
        } else if let Some(r) = a.strip_prefix("+incdir+") {
            o.incdirs.extend(r.split('+').filter(|x| !x.is_empty()).map(PathBuf::from));
        } else if let Some(r) = a.strip_prefix("+define+") {
            for d in r.split('+').filter(|x| !x.is_empty()) {
                let mut it = d.splitn(2, '=');
                o.defines.push((it.next().unwrap().to_string(), it.next().unwrap_or("1").to_string()));
            }
        } else if let Some(r) = a.strip_prefix("+libext+") {
            o.libexts.extend(r.split('+').filter(|x| !x.is_empty()).map(|x| x.to_string()));
        } else if let Some(p) = a.strip_prefix('+') {
            o.plusargs.push(p.to_string());
        } else if a.starts_with('-') && a.len() > 1 {
            return Err(format!("unknown option {}", a));
        } else {
            o.files.push(PathBuf::from(a));
        }
        i += 1;
    }
    if o.files.is_empty() {
        return Err("no input files".into());
    }
    if o.libexts.is_empty() {
        o.libexts = vec![".v".into(), ".sv".into()];
    }
    Ok(o)
}

/// module names instantiated anywhere in `mods`
fn instantiated(mods: &[ast::Module]) -> std::collections::HashSet<String> {
    fn scan(items: &[ast::Item], out: &mut std::collections::HashSet<String>) {
        for it in items {
            match it {
                ast::Item::Inst(i) => {
                    out.insert(i.mname.clone());
                }
                ast::Item::GenFor(g) => scan(&g.items, out),
                ast::Item::GenIf(_, a, b) => {
                    scan(&a.items, out);
                    if let Some(b) = b {
                        scan(&b.items, out);
                    }
                }
                ast::Item::GenCase(_, l) => {
                    for (_, b) in l {
                        scan(&b.items, out)
                    }
                }
                ast::Item::GenBlock(b) => scan(&b.items, out),
                _ => {}
            }
        }
    }
    let mut out = std::collections::HashSet::new();
    for m in mods {
        scan(&m.items, &mut out);
    }
    out
}

fn parse_all(o: &Opts, files: &[PathBuf]) -> Result<(Vec<ast::Module>, Vec<String>), String> {
    let mut lx = lexer::Lexer::new();
    lx.incdirs = o.incdirs.clone();
    for (n, v) in &o.defines {
        lx.define(n, v);
    }
    for f in files {
        lx.lex_file(f).map_err(|e| format!("{}:{}: {}", e.file, e.line, e.msg))?;
    }
    let ts_marks = std::mem::take(&mut lx.ts_marks);
    let (toks, names) = lx.finish();
    if std::env::var_os("TALOS_PP").is_some() {
        // debugging aid: the preprocessed token stream, one source line per line
        let mut last = (u16::MAX, 0);
        let mut out = String::new();
        for t in &toks {
            if (t.file, t.line) != last {
                last = (t.file, t.line);
                out.push_str(&format!("\n{}:{}: ", names[t.file as usize], t.line));
            }
            match &t.t {
                lexer::Tok::Str(s) => out.push_str(&format!("{:?} ", s)),
                lexer::Tok::Id(s) | lexer::Tok::Num(s) | lexer::Tok::Sys(s) | lexer::Tok::Time(s) => out.push_str(&format!("{} ", s)),
                lexer::Tok::Kw(s) | lexer::Tok::Op(s) => out.push_str(&format!("{} ", s)),
                lexer::Tok::Eof => {}
            }
        }
        eprintln!("{}", out);
    }
    let mut p = parser::Parser::new(toks);
    p.ts_marks = ts_marks;
    if let Some(ts) = o.timescale {
        // the default `timescale: in effect from the first token
        p.ts_marks.insert(0, (0, Some(ts)));
    }
    let mods = p.parse().map_err(|e| format!("{}:{}: syntax error: {}", names.get(e.loc.file as usize).cloned().unwrap_or_default(), e.loc.line, e.msg))?;
    Ok((mods, names))
}

fn load(o: &Opts) -> Result<ir::Design, String> {
    // sources, then library files (-v), then modules found in library directories (-y)
    let mut files = o.files.clone();
    let mut libs: Vec<PathBuf> = o.libfiles.clone();
    let (mods, names) = loop {
        let mut all = files.clone();
        all.extend(libs.iter().cloned());
        let (mods, names) = parse_all(o, &all)?;
        if o.libdirs.is_empty() {
            break (mods, names);
        }
        let defined: std::collections::HashSet<String> = mods.iter().map(|m| m.name.clone()).collect();
        let mut found = false;
        for n in instantiated(&mods) {
            if defined.contains(&n) {
                continue;
            }
            'dirs: for d in &o.libdirs {
                for e in &o.libexts {
                    let p = d.join(format!("{}{}", n, e));
                    if p.exists() && !libs.contains(&p) {
                        libs.push(p);
                        found = true;
                        break 'dirs;
                    }
                }
            }
        }
        if !found {
            break (mods, names);
        }
    };
    files.clear();
    let lib_names: Vec<String> = libs.iter().map(|p| p.display().to_string()).collect();
    let mut el = elab::Elab::new();
    el.cli_params = o.params.clone();
    el.specify = o.specify;
    for (k, n) in names.iter().enumerate() {
        if lib_names.contains(n) {
            el.lib_files.insert(k);
        }
    }
    el.elaborate(mods, o.top.as_deref(), names.clone())
        .map_err(|e| format!("{}:{}: {}", names.get(e.loc.file as usize).cloned().unwrap_or_default(), e.loc.line, e.msg))?;
    Ok(el.d)
}

/// `talos cov merge|report`: functional coverage databases
fn cov_cmd(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    let mut out = None;
    let mut files = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            out = Some(args[i + 1].clone());
            i += 2;
        } else {
            files.push(args[i].clone());
            i += 1;
        }
    }
    if !matches!(sub, "merge" | "report") || files.is_empty() {
        eprint!("{}", USAGE);
        return 2;
    }
    let mut db = cover::db::Db::default();
    for f in &files {
        match cover::db::Db::load(f) {
            Ok(x) => db.merge(&x),
            Err(e) => {
                eprintln!("error: {}", e);
                return 1;
            }
        }
    }
    let text = if sub == "merge" { db.text() } else { db.report() };
    match out {
        Some(o) => {
            if let Err(e) = std::fs::write(&o, text) {
                eprintln!("error: {}: {}", o, e);
                return 1;
            }
        }
        None => print!("{}", text),
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let code = match cmd {
        "run" | "check" => match parse_opts(&args[1..]).and_then(|o| {
            vpi::set_args(&std::env::args().collect::<Vec<_>>());
            if cmd == "run" {
                for (m, entry) in &o.vpi_mods {
                    let path = vpi::find_module(m, &o.vpi_dirs).ok_or_else(|| format!("cannot find VPI module {}", m))?;
                    vpi::load_module(&path, entry.as_deref())?;
                }
            }
            Ok(o)
        }) {
            Ok(o) => match load(&o).and_then(|d| {
                if let Some(f) = &o.dpi_header {
                    std::fs::write(f, dpi::header(&d)).map_err(|e| format!("{}: {}", f, e))?;
                }
                if cmd == "run" {
                    let mut libs = Vec::new();
                    for (l, search) in &o.sv_libs {
                        let p = if *search { dpi::find_lib(l, &o.sv_roots) } else { Some(PathBuf::from(l)).filter(|p| p.is_file()) };
                        libs.push(p.ok_or_else(|| format!("cannot find DPI library {}", l))?);
                    }
                    if !d.dpi.imports.is_empty() || !d.dpi.exports.is_empty() || !libs.is_empty() {
                        dpi::load(&d, &libs)?;
                    }
                }
                Ok(d)
            }) {
                Ok(d) => {
                    for n in &d.notes {
                        eprintln!("note: {}", n);
                    }
                    if cmd == "check" {
                        eprintln!("ok: {} variables, {} processes, {} functions", d.vars.len(), d.procs.len(), d.funcs.len());
                        0
                    } else {
                        let d = Rc::new(d);
                        dpi::attach(&d);
                        if o.two_state && !o.jit {
                            eprintln!("warning: --two-state has no effect without --jit");
                        }
                        let d_files = d.files.clone();
                        let mut k = sim::Kernel::new(d, sim::SimOptions { two_state: o.two_state && o.jit, max_time: o.max_time, plusargs: o.plusargs.clone() });
                        if o.jit {
                            match jit::install(&mut k) {
                                Ok(rep) => {
                                    if o.jit_report {
                                        for l in rep {
                                            eprintln!("{}", l);
                                        }
                                    }
                                }
                                Err(e) => eprintln!("warning: JIT unavailable ({}); interpreting", e),
                            }
                        }
                        vpi::attach(&mut k);
                        k.dump_fst = o.fst;
                        let t0 = std::time::Instant::now();
                        let r = k.simulate();
                        k.finish_dump();
                        if let Err(e) = cover::db::save_at_end(&k, o.coverage_db.as_deref()) {
                            eprintln!("error: coverage database: {}", e);
                        }
                        use std::io::Write;
                        let _ = k.out.flush();
                        if o.coverage || o.coverage_file.is_some() {
                            let rep = cover::report(&k);
                            if o.coverage {
                                print!("{}", rep);
                            }
                            if let Some(f) = &o.coverage_file {
                                if let Err(e) = std::fs::write(f, &rep) {
                                    eprintln!("error: cannot write {}: {}", f, e);
                                }
                            }
                        }
                        if o.stats {
                            eprintln!("time={} wall={:.3}s {:?}", k.time, t0.elapsed().as_secs_f64(), k.stats);
                            for l in sva::summary(&k) {
                                eprintln!("{}", l);
                            }
                        }
                        match r {
                            Ok(()) => 0,
                            Err(e) => {
                                // name the file of a run-time error location
                                let e = match e.find(" [at file ") {
                                    Some(p) => {
                                        let rest = &e[p + 10..];
                                        let mut it = rest.trim_end_matches(']').splitn(3, ' ');
                                        let f: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(usize::MAX);
                                        let line = it.nth(1).unwrap_or("?");
                                        match d_files.get(f) {
                                            Some(n) => format!("{} ({}:{})", &e[..p], n, line),
                                            None => e.clone(),
                                        }
                                    }
                                    None => e,
                                };
                                eprintln!("error at time {}: {}", k.time, e);
                                1
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("{}", e);
                    1
                }
            },
            Err(e) => {
                eprintln!("{}\n\n{}", e, USAGE);
                2
            }
        },
        "cov" => cov_cmd(&args[1..]),
        "version" | "--version" => {
            println!("talos {}", env!("CARGO_PKG_VERSION"));
            0
        }
        _ => {
            eprint!("{}", USAGE);
            2
        }
    };
    std::process::exit(code);
}
