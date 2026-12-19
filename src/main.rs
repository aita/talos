//! talos: command-line driver.

mod ast;
mod cont;
mod elab;
mod eval;
mod fmt;
mod heap;
mod ir;
mod jit;
mod lexer;
mod parser;
mod sim;
mod sva;
mod value;

use std::path::PathBuf;
use std::rc::Rc;

const USAGE: &str = "talos - a SystemVerilog simulator

usage:
  talos run [options] files...     elaborate and simulate
  talos check [options] files...   parse and elaborate only
  talos version

options:
  --top NAME          top-level module (default: all uninstantiated modules)
  --max-time T        stop after simulation time T
  -D NAME[=VAL]       define a macro
  -I DIR              include directory
  +ARG                plusarg visible to $test$plusargs / $value$plusargs
  --stats             print kernel statistics and an assertion summary to stderr
  --jit               compile static processes to native code (2-state:
                      x/z initial values become 0, like Verilator)
  --jit-report        with --jit: list what was compiled and why not
";

struct Opts {
    top: Option<String>,
    max_time: Option<u64>,
    defines: Vec<(String, String)>,
    incdirs: Vec<PathBuf>,
    plusargs: Vec<String>,
    files: Vec<PathBuf>,
    stats: bool,
    jit: bool,
    jit_report: bool,
}

fn parse_opts(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts { top: None, max_time: None, defines: vec![], incdirs: vec![], plusargs: vec![], files: vec![], stats: false, jit: false, jit_report: false };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut next = || -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{} needs a value", a))
        };
        if a == "--top" {
            o.top = Some(next()?);
        } else if a == "--max-time" {
            o.max_time = Some(next()?.parse().map_err(|_| "bad --max-time")?);
        } else if a == "--jit" {
            o.jit = true;
        } else if a == "--jit-report" {
            o.jit = true;
            o.jit_report = true;
        } else if a == "--stats" {
            o.stats = true;
        } else if let Some(d) = a.strip_prefix("-D") {
            let d = if d.is_empty() { next()? } else { d.to_string() };
            let mut it = d.splitn(2, '=');
            o.defines.push((it.next().unwrap().to_string(), it.next().unwrap_or("1").to_string()));
        } else if let Some(d) = a.strip_prefix("-I") {
            let d = if d.is_empty() { next()? } else { d.to_string() };
            o.incdirs.push(PathBuf::from(d));
        } else if let Some(p) = a.strip_prefix('+') {
            o.plusargs.push(p.to_string());
        } else if a.starts_with('-') {
            return Err(format!("unknown option {}", a));
        } else {
            o.files.push(PathBuf::from(a));
        }
        i += 1;
    }
    if o.files.is_empty() {
        return Err("no input files".into());
    }
    Ok(o)
}

fn load(o: &Opts) -> Result<ir::Design, String> {
    let mut lx = lexer::Lexer::new();
    lx.incdirs = o.incdirs.clone();
    for (n, v) in &o.defines {
        lx.define(n, v);
    }
    for f in &o.files {
        lx.lex_file(f).map_err(|e| format!("{}:{}: {}", e.file, e.line, e.msg))?;
    }
    let (toks, files) = lx.finish();
    let mut p = parser::Parser::new(toks);
    let mods = p.parse().map_err(|e| format!("{}:{}: syntax error: {}", files.get(e.loc.file as usize).cloned().unwrap_or_default(), e.loc.line, e.msg))?;
    let mut el = elab::Elab::new();
    el.elaborate(mods, o.top.as_deref(), files.clone())
        .map_err(|e| format!("{}:{}: {}", files.get(e.loc.file as usize).cloned().unwrap_or_default(), e.loc.line, e.msg))?;
    Ok(el.d)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let code = match cmd {
        "run" | "check" => match parse_opts(&args[1..]) {
            Ok(o) => match load(&o) {
                Ok(d) => {
                    for n in &d.notes {
                        eprintln!("note: {}", n);
                    }
                    if cmd == "check" {
                        eprintln!("ok: {} variables, {} processes, {} functions", d.vars.len(), d.procs.len(), d.funcs.len());
                        0
                    } else {
                        let d = Rc::new(d);
                        let mut k = sim::Kernel::new(d, sim::SimOptions { two_state: o.jit, max_time: o.max_time, plusargs: o.plusargs.clone() });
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
                        let t0 = std::time::Instant::now();
                        let r = k.simulate();
                        use std::io::Write;
                        let _ = k.out.flush();
                        if o.stats {
                            eprintln!("time={} wall={:.3}s {:?}", k.time, t0.elapsed().as_secs_f64(), k.stats);
                            for l in sva::summary(&k) {
                                eprintln!("{}", l);
                            }
                        }
                        match r {
                            Ok(()) => 0,
                            Err(e) => {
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
