//! talos: command-line driver.

mod ast;
mod check;
mod check_names;
mod cli;
mod codecov;
mod cont;
mod dist;
mod cover;
mod diag;
mod dpi;
mod elab;
mod endless;
mod eval;
mod fmt;
mod gc;
mod heap;
mod interrupt;
mod ir;
mod jit;
mod jit_shared;
mod lexer;
mod libmap;
mod lint;
mod obj;
mod rand;
mod parser;
mod pp_cond;
mod scan;
mod refwait;
mod sdyn;
mod sim;
mod sdf;
mod sdf_annotate;
mod specify;
mod specify_path;
mod strs;
mod switch;
mod sva;
mod uvm_dpi;
mod value;
mod vpi;

use std::path::PathBuf;
use std::rc::Rc;

use cli::{Cmd, CliErr, Opts};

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
                ast::Item::Config(c) => {
                    out.extend(c.design.iter().map(|d| d.1.clone()));
                    for r in &c.rules {
                        if let ast::ConfigAct::Use { cell: Some((_, n)), config: false, .. } = &r.act {
                            out.insert(n.clone());
                        }
                    }
                }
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

/// timescale marks of the lexer: token index, `timescale
type TsMarks = Vec<(usize, Option<(i32, i32)>)>;
type UdMarks = Vec<(usize, Option<bool>)>;

/// the library map, and the library of every source file read
#[derive(Default)]
struct SrcLibs {
    map: libmap::LibMap,
    files: Vec<String>,
}

/// preprocess and tokenize `files`
fn lex_all(o: &Opts, files: &[PathBuf], map: &mut SrcLibs) -> Result<(Vec<lexer::Token>, Vec<String>, TsMarks, UdMarks), String> {
    let mut lx = lexer::Lexer::new();
    map.files.clear();
    lx.incdirs = o.incdirs.clone();
    lx.set_std(o.std.as_deref(), o.std_v.as_deref())?;
    for (n, v) in &o.defines {
        lx.define(n, v);
    }
    for f in files {
        let first = lx.files.len();
        if !map.map.is_empty() {
            lx.incdirs = map.map.incdirs(f)?;
            lx.incdirs.extend(o.incdirs.iter().cloned());
        }
        lx.lex_top_file(f).map_err(|e| format!("{}:{}: {}", e.file, e.line, e.msg))?;
        if !map.map.is_empty() {
            // (what a file includes is in its library)
            map.files.resize(first, libmap::WORK.into());
            map.files.resize(lx.files.len(), map.map.library(f)?);
        }
    }
    for (n, text) in &map.map.configs {
        lx.lex_source(n, text, None).map_err(|e| format!("{}:{}: {}", e.file, e.line, e.msg))?;
    }
    lx.add_weak_reference();
    let ts_marks = std::mem::take(&mut lx.ts_marks);
    let ud_marks = std::mem::take(&mut lx.ud_marks);
    let (toks, names) = lx.finish();
    Ok((toks, names, ts_marks, ud_marks))
}

/// The report of an error: `first`, the message a stage stopped at, then
/// what `rerun`, the same stage collecting its errors, found besides it
/// (see diag.rs).
fn all_errors(o: &Opts, names: &[String], first: (ast::Loc, String), rerun: impl FnOnce()) -> String {
    let at = |(l, m): &(ast::Loc, String)| format!("{}:{}: {}", names.get(l.file as usize).cloned().unwrap_or_default(), l.line, m);
    let mut out = at(&first);
    if o.max_errors == 1 {
        return out;
    }
    let max = if o.max_errors == 0 { usize::MAX } else { o.max_errors as usize };
    // the design is known to be wrong: whatever happens past its first
    // error must not hide that one
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    // (one more than is printed, to know whether there are more)
    diag::start(max.saturating_add(1));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(rerun));
    std::panic::set_hook(hook);
    let mut rest = diag::finish();
    rest.retain(|e| *e != first);
    let more = rest.len() + 1 > max;
    rest.truncate(max - 1);
    for e in &rest {
        out.push('\n');
        out.push_str(&at(e));
    }
    if more {
        out.push_str(&format!("\ntoo many errors: only the first {} are shown (--max-errors)", max));
    } else if !rest.is_empty() {
        out.push_str(&format!("\n{} errors", rest.len() + 1));
    }
    out
}

fn parse_all(o: &Opts, files: &[PathBuf], map: &mut SrcLibs) -> Result<(Vec<ast::Module>, Vec<String>), String> {
    let (toks, names, ts_marks, ud_marks) = lex_all(o, files, map)?;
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
    let parser = |toks| {
        let mut p = parser::Parser::new(toks);
        p.ts_marks = ts_marks.clone();
        p.ud_marks = ud_marks.clone();
        p.mtm = o.mtm;
        if let Some(ts) = o.timescale {
            // the default `timescale: in effect from the first token
            p.ts_marks.insert(0, (0, Some(ts)));
        }
        p
    };
    let mut p = parser(toks);
    let mods = p.parse().map_err(|e| {
        all_errors(o, &names, (e.loc, format!("syntax error: {}", e.msg)), || {
            let _ = parser(p.into_toks()).parse();
        })
    })?;
    Ok((mods, names))
}

fn load(o: &Opts) -> Result<ir::Design, String> {
    // sources, then library files (-v), then modules found in library directories (-y)
    let mut files = o.files.clone();
    let mut libs: Vec<PathBuf> = o.libfiles.clone();
    let mut map = SrcLibs { map: libmap::LibMap::read(&o.libmaps)?, files: vec![] };
    let (mut mods, names) = loop {
        let mut all = files.clone();
        all.extend(libs.iter().cloned());
        let (mods, names) = parse_all(o, &all, &mut map)?;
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
    // configurations are not design elements of the checks and elaboration
    let mut configs = Vec::new();
    mods.retain(|m| match m.items.first() {
        Some(ast::Item::Config(c)) if m.kind == ast::UnitKind::Config => {
            configs.push(c.clone());
            false
        }
        _ => true,
    });
    let lib_names: Vec<String> = libs.iter().map(|p| p.display().to_string()).collect();
    check::check(&mods, o.relaxed_order).map_err(|e| {
        all_errors(o, &names, (e.loc, e.msg), || {
            let _ = check::check(&mods, o.relaxed_order);
        })
    })?;
    let elab = || {
        let mut el = elab::Elab::new();
        el.cli_params = o.params.clone();
        el.specify = o.specify;
        el.relaxed_order = o.relaxed_order;
        el.libs.files = map.files.clone();
        el.libs.order = if map.map.is_empty() { vec![] } else { map.map.order() };
        el.libs.configs = configs.clone();
        el.allow_no_top = o.cmd != cli::Cmd::Run;
        for (k, n) in names.iter().enumerate() {
            if lib_names.contains(n) {
                el.lib_files.insert(k);
            }
        }
        el
    };
    let mut el = elab();
    if let Err(e) = el.elaborate(&mods, o.top.as_deref(), names.clone()) {
        drop(el);
        return Err(all_errors(o, &names, (e.loc, e.msg), || {
            let _ = elab().elaborate(&mods, o.top.as_deref(), names.clone());
        }));
    }
    if o.lint {
        lint::source(&mods);
        lint::design(&el.d, &mods);
    }
    drop(mods);
    el.d.specify.mtm = o.mtm as usize;
    Ok(el.d)
}


/// `talos preprocess`: the preprocessed source, re-readable by talos and
/// other tools (`line directives keep the source locations)
fn preprocess(o: &Opts) -> Result<String, String> {
    let (toks, names, ts_marks, ud_marks) = lex_all(o, &o.files, &mut SrcLibs::default())?;
    let mut out = String::new();
    // current output position: file, line (None: emit a `line directive)
    let mut cur: Option<(u16, u32)> = None;
    let mut marks = ts_marks.iter().peekable();
    let mut uds = ud_marks.iter().peekable();
    let mut first_on_line = true;
    if let Some((u, p)) = o.timescale {
        out.push_str(&format!("`timescale {}/{}\n", time_unit(u), time_unit(p)));
    }
    for (k, t) in toks.iter().enumerate() {
        if matches!(t.t, lexer::Tok::Eof) {
            break;
        }
        while let Some((at, ts)) = marks.peek() {
            if *at > k {
                break;
            }
            if let Some((u, p)) = ts {
                if !first_on_line {
                    out.push('\n');
                }
                out.push_str(&format!("`timescale {}/{}\n", time_unit(*u), time_unit(*p)));
                first_on_line = true;
                cur = None;
            }
            marks.next();
        }
        while let Some((at, ud)) = uds.peek() {
            if *at > k {
                break;
            }
            if !first_on_line {
                out.push('\n');
            }
            out.push_str(match ud {
                Some(true) => "`unconnected_drive pull1\n",
                Some(false) => "`unconnected_drive pull0\n",
                None => "`nounconnected_drive\n",
            });
            first_on_line = true;
            cur = None;
            uds.next();
        }
        match cur {
            Some((f, l)) if f == t.file && t.line >= l && t.line - l <= 8 => {
                for _ in l..t.line {
                    out.push('\n');
                    first_on_line = true;
                }
            }
            Some((f, l)) if f == t.file && t.line == l => {}
            _ => {
                if !first_on_line {
                    out.push('\n');
                }
                let name = names.get(t.file as usize).map_or("", |s| s.as_str());
                out.push_str(&format!("`line {} {} 0\n", t.line, sv_string(name)));
                first_on_line = true;
            }
        }
        cur = Some((t.file, t.line));
        if !first_on_line {
            out.push(' ');
        }
        first_on_line = false;
        match &t.t {
            lexer::Tok::Str(s) => out.push_str(&sv_string(s)),
            lexer::Tok::Id(s) => {
                let simple = s.chars().next().map_or(false, |c| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
                // `plain`: a keyword of 1800-2017 used as an identifier under
                // an older keyword set; escape it so the output reads the same
                if simple && !t.plain {
                    out.push_str(s);
                } else {
                    out.push_str(&format!("\\{} ", s));
                }
            }
            lexer::Tok::Num(s) | lexer::Tok::Sys(s) | lexer::Tok::Time(s) => out.push_str(s),
            lexer::Tok::Kw(s) | lexer::Tok::Op(s) => out.push_str(s),
            lexer::Tok::Eof => {}
        }
    }
    if !first_on_line {
        out.push('\n');
    }
    Ok(out)
}

/// a string literal with SystemVerilog escapes
fn sv_string(s: &str) -> String {
    let mut out = String::from("\"");
    for b in s.bytes() {
        match b {
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{:03o}", b)),
        }
    }
    out.push('"');
    out
}

/// a power-of-ten time exponent as a time literal (-9: 1ns, -8: 10ns)
fn time_unit(e: i32) -> String {
    const UNITS: [&str; 6] = ["s", "ms", "us", "ns", "ps", "fs"];
    let k = ((2 - e).div_euclid(3)).clamp(0, 5);
    let mag = 10i64.pow((e + 3 * k).clamp(0, 2) as u32);
    format!("{}{}", mag, UNITS[k as usize])
}

/// write `text` to `out` or to stdout
fn emit(out: Option<&str>, text: &str) -> Result<(), String> {
    match out {
        Some(f) => std::fs::write(f, text).map_err(|e| format!("{}: {}", f, e)),
        None => {
            use std::io::Write;
            let mut so = std::io::stdout().lock();
            // a closed pipe (talos preprocess x.sv | head) is not an error
            let _ = so.write_all(text.as_bytes());
            let _ = so.flush();
            Ok(())
        }
    }
}

/// `talos cov merge|report`: functional coverage databases
fn cov_cmd(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    match sub {
        "-h" | "--help" | "help" => {
            print!("{}", cli::COV_HELP);
            return 0;
        }
        "merge" | "report" => {}
        "" => return cli::usage_error("cov", "missing subcommand (merge or report)"),
        _ => {
            let msg = match cli::suggest(sub, ["merge", "report"].into_iter()) {
                Some(c) => format!("unknown cov subcommand '{}' (did you mean '{}'?)", sub, c),
                None => format!("unknown cov subcommand '{}' (expected merge or report)", sub),
            };
            return cli::usage_error("cov", &msg);
        }
    }
    let mut out = None;
    let mut files = Vec::new();
    let mut i = 1;
    let mut only_files = false;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if only_files || !a.starts_with('-') || a == "-" {
            files.push(a.clone());
        } else if a == "--" {
            only_files = true;
        } else if a == "-h" || a == "--help" {
            print!("{}", cli::COV_HELP);
            return 0;
        } else if a == "-o" || a == "--output" {
            match args.get(i) {
                Some(v) => out = Some(v.clone()),
                None => return cli::usage_error("cov", &format!("option '{}' needs a value (OUT)", a)),
            }
            i += 1;
        } else if let Some(v) = a.strip_prefix("--output=") {
            out = Some(v.to_string());
        } else {
            let name = a.split('=').next().unwrap_or(a);
            let msg = match cli::suggest(name, ["-o", "--output", "--help"].into_iter()) {
                Some(c) => format!("unknown option '{}' (did you mean '{}'?)", name, c),
                None => format!("unknown option '{}'", name),
            };
            return cli::usage_error("cov", &msg);
        }
    }
    if files.is_empty() {
        return cli::usage_error("cov", &format!("no coverage databases\nusage: talos cov {} [-o OUT] DB...", sub));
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
    match emit(out.as_deref(), &text) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {}", e);
            1
        }
    }
}

/// `talos help [COMMAND|env]`
fn help_cmd(args: &[String]) -> i32 {
    match args.first().map(|s| s.as_str()) {
        None => print!("{}", cli::main_help()),
        Some("env" | "environment") => print!("{}", cli::ENV_HELP),
        Some("cov") => print!("{}", cli::COV_HELP),
        Some("help") => print!("{}", cli::main_help()),
        Some("version") => println!("Usage: talos version\n\nPrint the version (also talos --version, talos -V)."),
        Some(c) => match Cmd::from_name(c) {
            Some(cmd) => print!("{}", cli::cmd_help(cmd)),
            None => {
                let msg = match cli::suggest(c, COMMANDS.iter().copied().chain(["env"])) {
                    Some(s) => format!("no help on '{}' (did you mean '{}'?)", c, s),
                    None => format!("no help on '{}' (commands: {}, env)", c, COMMANDS.join(", ")),
                };
                return cli::usage_error("", &msg);
            }
        },
    }
    0
}

const COMMANDS: &[&str] = &["run", "check", "preprocess", "dpi-header", "cov", "help", "version"];

/// run / check / preprocess / dpi-header
fn design_cmd(cmd: Cmd, args: &[String]) -> i32 {
    let o = match cli::parse(cmd, args) {
        Ok(o) => o,
        Err(CliErr::Help) => {
            print!("{}", cli::cmd_help(cmd));
            return 0;
        }
        Err(CliErr::Usage(m)) => return cli::usage_error(cmd.name(), &m),
    };
    let r = match o.cmd {
        Cmd::Preprocess => preprocess(&o).and_then(|text| emit(o.out.as_deref(), &text)).map(|_| 0),
        Cmd::DpiHeader => load(&o).and_then(|d| emit(o.out.as_deref(), &dpi::header(&d))).map(|_| 0),
        Cmd::Check | Cmd::Run => run(&o),
    };
    match r {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

/// talos check / run: the exit status
fn run(o: &Opts) -> Result<i32, String> {
    let is_run = o.cmd == Cmd::Run;
    // the command line as VPI reports it: command files are replaced by their
    // arguments. IEEE 1800-2017 38.29 lets a simulator pass a -f file as a
    // nested array; applications such as UVM read the entry after -f that
    // way, so -f must not be passed on as a plain string.
    let all: Vec<String> = std::env::args().collect();
    let mut argv: Vec<String> = all[..all.len().saturating_sub(o.argc_given)].to_vec();
    argv.extend(o.argv.iter().cloned());
    vpi::set_args(&argv);
    if is_run {
        interrupt::install();
        for (m, entry) in &o.vpi_mods {
            let path = vpi::find_module(m, &o.vpi_dirs).ok_or_else(|| format!("error: cannot find VPI module {}", m))?;
            vpi::load_module(&path, entry.as_deref()).map_err(|e| format!("error: {}", e))?;
        }
    }
    if o.lint {
        if let Some(r) = o.no_lint.iter().find(|r| !lint::RULES.iter().any(|(n, _)| n == r)) {
            let names = lint::RULES.iter().map(|(n, _)| *n);
            let hint = cli::suggest(r, names.clone()).map_or_else(|| format!("rules: {}", names.collect::<Vec<_>>().join(", ")), |n| format!("did you mean {}?", n));
            return Err(format!("error: --no-lint: unknown rule {} ({})", r, hint));
        }
        lint::start();
    }
    let mut d = load(o)?;
    let warnings = if o.lint { lint::finish(&d.files, &o.no_lint) } else { Vec::new() };
    if is_run {
        endless::mark(&mut d);
    }
    if o.code_coverage || d.code_cov.wanted {
        codecov::instrument(&mut d);
    }
    if let Some(f) = &o.dpi_header {
        std::fs::write(f, dpi::header(&d)).map_err(|e| format!("error: {}: {}", f, e))?;
    }
    if is_run {
        let mut libs = Vec::new();
        for l in &o.sv_libs {
            let p = PathBuf::from(l);
            let p = if p.is_file() { Some(p) } else { dpi::find_lib(l, &o.sv_roots) };
            libs.push(p.ok_or_else(|| format!("error: cannot find DPI library {}", l))?);
        }
        if o.uvm_dpi {
            libs.push(uvm_dpi::library(o)?);
        }
        if !d.dpi.imports.is_empty() || !d.dpi.exports.is_empty() || !libs.is_empty() {
            dpi::load(&d, &libs)?;
        }
        // DPI libraries may use VPI (vpi_handle_by_name, vpi_put_value, ...)
        if !libs.is_empty() {
            vpi::enable();
        }
    }
    for m in &d.elab_msgs {
        println!("{}", m);
    }
    for n in &d.notes {
        eprintln!("note: {}", n);
    }
    if !is_run {
        for w in &warnings {
            eprintln!("{}", w);
        }
        eprintln!("ok: {} variables, {} processes, {} functions", d.vars.len(), d.procs.len(), d.funcs.len());
        if !warnings.is_empty() {
            eprintln!("{} warning{}", warnings.len(), if warnings.len() == 1 { "" } else { "s" });
        }
        return Ok((o.lint_error && !warnings.is_empty()) as i32);
    }
    let d = Rc::new(d);
    dpi::attach(&d);
    let d_files = d.files.clone();
    let mut k = sim::Kernel::new(d, sim::SimOptions { two_state: o.two_state, max_time: o.max_time, max_deltas: o.max_deltas, plusargs: o.plusargs.clone() });
    if o.use_jit() {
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
    if let Some(f) = &o.wave {
        k.dump_all(f, &o.wave_scopes, o.wave_depth.unwrap_or(0) as usize).map_err(|e| format!("error: {}", e))?;
    }
    let t0 = std::time::Instant::now();
    interrupt::arm();
    let r = k.simulate();
    k.finish_dump();
    // an output file that cannot be written makes the exit status 1
    let mut write_failed = false;
    if let Err(e) = cover::db::save_at_end(&k, o.coverage_db.as_deref()) {
        eprintln!("error: coverage database: {}", e);
        write_failed = true;
    }
    use std::io::Write;
    let _ = k.out.flush();
    if o.coverage || o.coverage_file.is_some() {
        let mut rep = cover::report(&k);
        rep += &codecov::report(&mut k);
        if o.coverage {
            print!("{}", rep);
        }
        if let Some(f) = &o.coverage_file {
            if let Err(e) = std::fs::write(f, &rep) {
                eprintln!("error: cannot write {}: {}", f, e);
                write_failed = true;
            }
        }
    }
    if o.stats {
        eprintln!("time={} wall={:.3}s {:?}", k.time, t0.elapsed().as_secs_f64(), k.stats);
        for l in sva::summary(&k) {
            eprintln!("{}", l);
        }
    }
    if let Some((sig, at)) = &k.interrupted {
        let what = if *sig == interrupt::SIGTERM { "terminated" } else { "interrupted" };
        eprintln!("{} at time {}{}", what, k.time, at);
    }
    match r {
        // (as a shell reports a process that the signal ended)
        Ok(()) if k.interrupted.is_some() => Ok(128 + k.interrupted.as_ref().map_or(0, |x| x.0)),
        Ok(()) => Ok(if k.fatal || write_failed || (o.error_exit && k.errors > 0) { 1 } else { 0 }),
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
            Ok(1)
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = match args.first() {
        Some(a) => a.as_str(),
        None => {
            eprint!("{}", cli::main_help());
            std::process::exit(cli::EXIT_USAGE);
        }
    };
    let code = match first {
        "-h" | "--help" => {
            print!("{}", cli::main_help());
            0
        }
        "help" => help_cmd(&args[1..]),
        "version" | "--version" | "-V" => {
            println!("talos {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "cov" => cov_cmd(&args[1..]),
        c => match Cmd::from_name(c) {
            Some(cmd) => design_cmd(cmd, &args[1..]),
            // talos FILE... / talos --jit FILE...: talos run
            None if c.starts_with('-') || c.starts_with('+') || c.contains('.') || c.contains('/') || std::path::Path::new(c).exists() => design_cmd(Cmd::Run, &args),
            None => {
                let msg = match cli::suggest(c, COMMANDS.iter().copied()) {
                    Some(s) => format!("unknown command '{}' (did you mean '{}'?)", c, s),
                    None => format!("unknown command '{}'", c),
                };
                cli::usage_error("", &msg)
            }
        },
    };
    std::process::exit(code);
}
