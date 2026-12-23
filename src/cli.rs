//! Command-line parsing and help texts.
//!
//! Every command shares one option table (`SPECS`): canonical long options
//! (lowercase, hyphenated, `--opt VALUE` or `--opt=VALUE`), their short
//! forms, and the compatibility spellings of iverilog / vvp and of
//! Questa / Xcelium. Patterns that a table cannot express (attached values
//! such as `-DNAME`, `+define+...`, `-g*`) are handled in `parse`.

use std::path::PathBuf;

/// exit code of a usage error (unknown option, missing value, no input files)
pub const EXIT_USAGE: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Run,
    Check,
    Preprocess,
    DpiHeader,
}

impl Cmd {
    pub fn name(self) -> &'static str {
        match self {
            Cmd::Run => "run",
            Cmd::Check => "check",
            Cmd::Preprocess => "preprocess",
            Cmd::DpiHeader => "dpi-header",
        }
    }
    fn bit(self) -> u8 {
        match self {
            Cmd::Run => RUN,
            Cmd::Check => CHECK,
            Cmd::Preprocess => PP,
            Cmd::DpiHeader => HDR,
        }
    }
    pub fn from_name(s: &str) -> Option<Cmd> {
        match s {
            "run" => Some(Cmd::Run),
            "check" => Some(Cmd::Check),
            "preprocess" => Some(Cmd::Preprocess),
            "dpi-header" => Some(Cmd::DpiHeader),
            _ => None,
        }
    }
}

pub struct Opts {
    /// the command; `-E` turns run / check into preprocess
    pub cmd: Cmd,
    pub top: Option<String>,
    pub max_time: Option<u64>,
    /// 0: no limit
    pub max_deltas: u64,
    /// --lint: warnings about legal but suspicious code (lint.rs)
    pub lint: bool,
    pub no_lint: Vec<String>,
    pub lint_error: bool,
    /// errors of the source reported in one run (0: all)
    pub max_errors: u64,
    pub defines: Vec<(String, String)>,
    pub incdirs: Vec<PathBuf>,
    pub plusargs: Vec<String>,
    pub files: Vec<PathBuf>,
    pub libdirs: Vec<PathBuf>,
    pub libexts: Vec<String>,
    pub libfiles: Vec<PathBuf>,
    /// library map files
    pub libmaps: Vec<PathBuf>,
    pub stats: bool,
    /// $error and failed assertions make the exit status 1
    pub error_exit: bool,
    /// --jit / --no-jit; None: the default (the JIT)
    pub jit: Option<bool>,
    pub jit_report: bool,
    pub coverage: bool,
    pub code_coverage: bool,
    pub coverage_file: Option<String>,
    pub two_state: bool,
    pub vpi_dirs: Vec<PathBuf>,
    /// VPI modules: name or path, optional entry point
    pub vpi_mods: Vec<(String, Option<String>)>,
    pub timescale: Option<(i32, i32)>,
    /// parameter overrides of the top-level modules (-P)
    pub params: Vec<(String, String)>,
    pub fst: bool,
    /// --wave FILE: dump the waveform without $dumpvars
    pub wave: Option<String>,
    pub wave_scopes: Vec<String>,
    pub wave_depth: Option<u64>,
    pub coverage_db: Option<String>,
    pub specify: bool,
    /// nets, variables and parameters may be used before their declaration
    pub relaxed_order: bool,
    /// the value of min:typ:max expressions used: 0 min, 1 typ, 2 max
    pub mtm: u8,
    /// DPI-C libraries: a path, or a name searched in the --sv-root directories
    pub sv_libs: Vec<String>,
    pub sv_roots: Vec<PathBuf>,
    pub dpi_header: Option<String>,
    /// -o: output of preprocess / dpi-header (ignored by run / check)
    pub out: Option<String>,
    /// --std: language version (as given; -gYEAR gives 1364-YEAR / 1800-YEAR)
    pub std: Option<String>,
    /// --std-v: language version of .v / .vh / .vlib files
    pub std_v: Option<String>,
    /// --uvm-dpi: build (or reuse) and load UVM's DPI-C library
    pub uvm_dpi: bool,
    /// the arguments with command files replaced by their contents (what
    /// vpi_get_vlog_info reports), and how many arguments were given
    pub argv: Vec<String>,
    pub argc_given: usize,
}

impl Opts {
    fn new(cmd: Cmd) -> Opts {
        Opts {
            cmd,
            top: None,
            max_time: None,
            max_deltas: 10_000_000,
            max_errors: 20,
            lint: false,
            no_lint: Vec::new(),
            lint_error: false,
            defines: vec![],
            incdirs: vec![],
            plusargs: vec![],
            files: vec![],
            libdirs: vec![],
            libexts: vec![],
            libfiles: vec![],
            libmaps: vec![],
            stats: false,
            error_exit: false,
            jit: None,
            jit_report: false,
            coverage: false,
            code_coverage: false,
            coverage_file: None,
            two_state: false,
            vpi_dirs: vec![],
            vpi_mods: vec![],
            timescale: None,
            params: vec![],
            fst: false,
            wave: None,
            wave_scopes: Vec::new(),
            wave_depth: None,
            coverage_db: None,
            specify: true,
            relaxed_order: false,
            mtm: 1,
            sv_libs: vec![],
            sv_roots: vec![],
            dpi_header: None,
            out: None,
            std: None,
            std_v: None,
            uvm_dpi: false,
            argv: vec![],
            argc_given: 0,
        }
    }
}

/// why parsing stopped without options
pub enum CliErr {
    /// -h / --help: print the command's help, exit 0
    Help,
    /// a usage error (exit 2)
    Usage(String),
}

impl From<String> for CliErr {
    fn from(s: String) -> CliErr {
        CliErr::Usage(s)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    File,
    Include,
    Define,
    LibDir,
    LibFile,
    LibExt,
    LibMap,
    Top,
    Param,
    Timescale,
    Std,
    StdV,
    MaxTime,
    MaxDeltas,
    MaxErrors,
    Lint,
    NoLint,
    LintError,
    Seed,
    Stats,
    ErrorExit,
    Jit,
    NoJit,
    TwoState,
    JitReport,
    Fst,
    Wave,
    WaveScope,
    WaveDepth,
    Specify,
    NoSpecify,
    RelaxedOrder,
    DelaySelect,
    Coverage,
    CodeCoverage,
    CoverageDb,
    CoverageReport,
    Vpi,
    VpiDir,
    VpiModule,
    SvLib,
    SvRoot,
    SvLiblist,
    UvmDpi,
    DpiHeader,
    Output,
    Preprocess,
    Help,
    /// accepted for compatibility and ignored
    Ignore,
    /// accepted for compatibility with its value, and ignored
    IgnoreValue,
    /// documentation only (patterns such as FILES... and +NAME)
    Doc,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Grp {
    Input,
    Sim,
    Engine,
    Wave,
    Timing,
    Cov,
    Vpi,
    Dpi,
    Output,
    General,
    /// compatibility spellings: parsed, listed in their own section
    Compat,
}

const GROUPS: [(Grp, &str); 10] = [
    (Grp::Input, "Input"),
    (Grp::Sim, "Simulation"),
    (Grp::Engine, "Engine"),
    (Grp::Wave, "Waveforms"),
    (Grp::Timing, "Timing"),
    (Grp::Cov, "Coverage"),
    (Grp::Vpi, "VPI"),
    (Grp::Dpi, "DPI"),
    (Grp::Output, "Output"),
    (Grp::General, "General"),
];

const RUN: u8 = 1;
const CHECK: u8 = 2;
const PP: u8 = 4;
const HDR: u8 = 8;
const ALL: u8 = RUN | CHECK | PP | HDR;
/// commands that read a design (not only preprocess)
const DESIGN: u8 = RUN | CHECK | HDR;

struct Spec {
    /// exact spellings (long names without `=`), canonical first
    names: &'static [&'static str],
    /// takes a value
    val: bool,
    act: Act,
    grp: Grp,
    /// commands whose help lists it
    cmds: u8,
    /// left column of the help
    disp: &'static str,
    help: &'static str,
}

const fn s(names: &'static [&'static str], val: bool, act: Act, grp: Grp, cmds: u8, disp: &'static str, help: &'static str) -> Spec {
    Spec { names, val, act, grp, cmds, disp, help }
}

#[rustfmt::skip]
static SPECS: &[Spec] = &[
    // ------------------------------------------------------------- Input
    s(&[], false, Act::Doc, Grp::Input, ALL, "FILES...",
      "Verilog / SystemVerilog source files"),
    s(&["--file", "-f"], true, Act::File, Grp::Input, ALL, "-f, --file FILE",
      "read more options and files from FILE (whitespace\nseparated; // comments and # comment lines; $(VAR) and ${VAR} expand environment variables)"),
    s(&["--include", "-I"], true, Act::Include, Grp::Input, ALL, "-I, --include DIR",
      "add DIR to the `include search path"),
    s(&["--define", "-D"], true, Act::Define, Grp::Input, ALL, "-D, --define NAME[=VAL]",
      "define a macro (VAL defaults to 1)"),
    s(&["--lib-dir", "-y"], true, Act::LibDir, Grp::Input, DESIGN, "-y, --lib-dir DIR",
      "library directory: an undefined module M is read from DIR/M.v or\nDIR/M.sv (see --lib-ext)"),
    s(&["--lib-file", "-v"], true, Act::LibFile, Grp::Input, DESIGN, "-v, --lib-file FILE",
      "library file: only its modules that are instantiated are used"),
    s(&["--lib-ext", "-Y"], true, Act::LibExt, Grp::Input, DESIGN, "--lib-ext EXT",
      "file extension of --lib-dir modules (repeatable; default .v and .sv)"),
    s(&["--libmap"], true, Act::LibMap, Grp::Input, DESIGN, "--libmap FILE",
      "library map file (IEEE 1800-2017 33.3): the libraries of the source\nfiles, for configurations (see --top)"),
    s(&["--relaxed-declaration-order", "-gno-strict-declaration", "-gno-strict-net-var-declaration", "-gno-strict-parameter-declaration"], false, Act::RelaxedOrder, Grp::Input, DESIGN, "--relaxed-declaration-order",
      "allow a net, variable or parameter to be used before its declaration\n(an error by default; iverilog -gno-strict-declaration)"),
    s(&["--top", "-s"], true, Act::Top, Grp::Input, DESIGN, "-s, --top NAME",
      "top-level module, or configuration that selects it (repeatable;\ndefault: every module that is not instantiated)"),
    s(&["--param", "-P"], true, Act::Param, Grp::Input, DESIGN, "-P, --param [TOP.]NAME=VALUE",
      "override a parameter of the top-level module(s)"),
    s(&["--timescale"], true, Act::Timescale, Grp::Input, ALL, "--timescale UNIT/PREC",
      "time unit / precision of modules without `timescale (e.g. 1ns/1ps)"),
    s(&["--std"], true, Act::Std, Grp::Input, ALL, "--std VERSION",
      "language version: 1364-1995, 1364-2001, 1364-2005, 1800-2005,\n1800-2009, 1800-2012, 1800-2017, 1800-2023 (short forms such as 2005, sv2017)"),
    s(&["--std-v"], true, Act::StdV, Grp::Input, ALL, "--std-v VERSION",
      "language version of .v / .vh / .vlib files"),
    s(&["--max-errors"], true, Act::MaxErrors, Grp::Input, DESIGN, "--max-errors N",
      "report at most N errors of the source (default 20, 0: all)"),
    s(&["--lint"], false, Act::Lint, Grp::Input, CHECK, "--lint",
      "warn about legal code that is likely wrong (see docs/lint.md);\n`// talos lint_off RULE` on a line turns a rule off for it"),
    s(&["--no-lint"], true, Act::NoLint, Grp::Input, CHECK, "--no-lint RULE,...",
      "--lint without these rules"),
    s(&["--lint-error"], false, Act::LintError, Grp::Input, CHECK, "--lint-error",
      "--lint, with exit status 1 if there is a warning"),
    // -------------------------------------------------------- Simulation
    s(&["--max-time"], true, Act::MaxTime, Grp::Sim, RUN, "--max-time T",
      "stop after simulation time T (in steps of the global time precision)"),
    s(&["--max-deltas"], true, Act::MaxDeltas, Grp::Sim, RUN, "--max-deltas N",
      "stop with an error after N delta cycles without time advance\n(a zero-delay loop; default 10000000, 0: no limit)"),
    s(&["--seed"], true, Act::Seed, Grp::Sim, RUN, "--seed N",
      "random seed (same as +ntb_random_seed=N)"),
    s(&[], false, Act::Doc, Grp::Sim, RUN, "+NAME[=VALUE]",
      "plusarg for $test$plusargs / $value$plusargs"),
    s(&["--error-exit"], false, Act::ErrorExit, Grp::Sim, RUN, "--error-exit",
      "exit with status 1 if the simulation reported an error: $error, an\nassertion that failed, an illegal bin hit"),
    s(&["--stats"], false, Act::Stats, Grp::Sim, RUN, "--stats",
      "print kernel statistics and an assertion summary to stderr"),
    // ------------------------------------------------------------ Engine
    s(&["--jit"], false, Act::Jit, Grp::Engine, RUN, "--jit",
      "compile processes to native code (the default; same 4-state results as\nthe interpreter)"),
    s(&["--no-jit", "--interp"], false, Act::NoJit, Grp::Engine, RUN, "--no-jit",
      "interpret every process (the reference engine)"),
    s(&["--two-state"], false, Act::TwoState, Grp::Engine, RUN, "--two-state",
      "2-state simulation (needs the JIT); faster (x/z initial values and x/z\nwritten by compiled code become 0, like Verilator)"),
    s(&["--jit-report"], false, Act::JitReport, Grp::Engine, RUN, "--jit-report",
      "list what was compiled and why not"),
    // --------------------------------------------------------- Waveforms
    s(&["--wave"], true, Act::Wave, Grp::Wave, RUN, "--wave FILE",
      "write the waveform of the whole run to FILE, without $dumpvars in the\ndesign: FST for a .fst file name or with --fst, else VCD. The design's\n$dumpfile, $dumpvars, $dumpoff ... are ignored"),
    s(&["--wave-scope"], true, Act::WaveScope, Grp::Wave, RUN, "--wave-scope NAME",
      "with --wave: only this scope (and those below it) or variable, by its\nhierarchical name, as top.dut (repeatable)"),
    s(&["--wave-depth"], true, Act::WaveDepth, Grp::Wave, RUN, "--wave-depth N",
      "with --wave: only N levels of scopes, 1: without those below (default\n0: all levels)"),
    s(&["--fst", "-fst"], false, Act::Fst, Grp::Wave, RUN, "--fst",
      "write $dumpfile / $dumpvars waveforms as FST instead of VCD (a .fst\nfile name also selects FST); without --wave, waveforms are\nwritten only when the design calls $dumpvars"),
    // ------------------------------------------------------------ Timing
    s(&["--specify", "-gspecify"], false, Act::Specify, Grp::Timing, DESIGN, "--specify",
      "apply specify blocks: module path delays, timing checks and\n$sdf_annotate (the default)"),
    s(&["--no-specify", "-gno-specify"], false, Act::NoSpecify, Grp::Timing, DESIGN, "--no-specify",
      "ignore specify blocks and $sdf_annotate (iverilog's default):\nzero-delay paths, no timing checks, delayed signals are copies"),
    s(&["--delay-select", "-T"], true, Act::DelaySelect, Grp::Timing, DESIGN, "--delay-select min|typ|max",
      "the value of min:typ:max expressions that is used (default typ;\n-Tmin / -Ttyp / -Tmax as in iverilog)"),
    // ---------------------------------------------------------- Coverage
    s(&["--coverage"], false, Act::Coverage, Grp::Cov, RUN, "--coverage",
      "print a functional coverage report at the end"),
    s(&["--code-coverage"], false, Act::CodeCoverage, Grp::Cov, RUN, "--code-coverage",
      "collect statement, toggle and FSM state coverage (also enabled\nwhen the design asks $coverage_get for them); --coverage and\n--coverage-report then include a code coverage report"),
    s(&["--coverage-db"], true, Act::CoverageDb, Grp::Cov, RUN, "--coverage-db FILE",
      "save the functional coverage database to FILE at the end (as\n$set_coverage_db_name does); see 'talos cov'"),
    s(&["--coverage-report"], true, Act::CoverageReport, Grp::Cov, RUN, "--coverage-report FILE",
      "write the functional coverage report to FILE"),
    // --------------------------------------------------------------- VPI
    s(&["--vpi"], true, Act::Vpi, Grp::Vpi, RUN, "--vpi PATH[:ENTRY]",
      "load the VPI module at PATH; call ENTRY instead of\nvlog_startup_routines if given"),
    s(&["--vpi-dir", "-M"], true, Act::VpiDir, Grp::Vpi, RUN, "--vpi-dir DIR",
      "directory searched by --vpi-module"),
    s(&["--vpi-module", "-m"], true, Act::VpiModule, Grp::Vpi, RUN, "--vpi-module NAME",
      "load VPI module NAME (NAME, NAME.vpi, NAME.so or NAME.vpl in the\n--vpi-dir directories or the current directory)"),
    // --------------------------------------------------------------- DPI
    s(&["--sv-lib", "-sv_lib"], true, Act::SvLib, Grp::Dpi, RUN, "--sv-lib PATH|NAME",
      "load a DPI-C shared library: PATH, or NAME, NAME.so or libNAME.so in\nthe --sv-root directories or the current directory"),
    s(&["--sv-root", "-sv_root"], true, Act::SvRoot, Grp::Dpi, RUN, "--sv-root DIR",
      "directory searched for --sv-lib libraries"),
    s(&["--sv-liblist", "-sv_liblist"], true, Act::SvLiblist, Grp::Dpi, RUN, "--sv-liblist FILE",
      "load the DPI-C libraries listed in FILE (one per line, # comments)"),
    s(&["--uvm-dpi"], false, Act::UvmDpi, Grp::Dpi, RUN, "--uvm-dpi",
      "compile UVM's own DPI-C code (src/dpi/uvm_dpi.cc of the UVM sources\nbeing compiled, or of $UVM_HOME) with the C++ compiler into a cached\nlibrary and load it (see 'talos help env')"),
    s(&["--dpi-header", "-dpiheader"], true, Act::DpiHeader, Grp::Dpi, RUN | CHECK, "--dpi-header FILE",
      "also write the C prototypes of the DPI imports and exports to FILE\n(see 'talos dpi-header')"),
    // ------------------------------------------------------------ Output
    s(&["--output", "-o"], true, Act::Output, Grp::Output, PP | HDR, "-o, --output FILE",
      "write the output to FILE instead of stdout"),
    // ----------------------------------------------------------- General
    s(&["--help", "-h"], false, Act::Help, Grp::General, ALL, "-h, --help",
      "print this help"),
    s(&[], false, Act::Doc, Grp::General, ALL, "--",
      "end of options: every later argument is a file"),
    // ----------------------------------------------- compatibility only
    s(&["-c", "-F"], true, Act::File, Grp::Compat, 0, "", ""),
    s(&["-l"], true, Act::LibFile, Grp::Compat, 0, "", ""),
    s(&["-E"], false, Act::Preprocess, Grp::Compat, 0, "", ""),
    s(&["-p", "-N"], true, Act::IgnoreValue, Grp::Compat, 0, "", ""),
    s(&["-V", "-i", "-u"], false, Act::Ignore, Grp::Compat, 0, "", ""),
];

/// iverilog -gYEAR: the --std value
const GEN_STD: &[(&str, &str)] = &[
    ("-g1995", "1364-1995"),
    ("-g2001", "1364-2001"),
    ("-g2001-noconfig", "1364-2001"),
    ("-g2005", "1364-2005"),
    ("-g2005-sv", "1800-2005"),
    ("-g2009", "1800-2009"),
    ("-g2012", "1800-2012"),
];

/// the "Compatibility aliases" section: spelling, meaning, commands
#[rustfmt::skip]
static COMPAT: &[(&str, &str, u8)] = &[
    ("-c FILE, -F FILE", "--file FILE", ALL),
    ("-DNAME[=VAL], -IDIR, -yDIR, -YEXT, -vFILE, -PNAME=VALUE", "value attached to the short option", ALL),
    ("+define+NAME[=VAL]+...", "--define (each name)", ALL),
    ("+incdir+DIR+...", "--include (each directory)", ALL),
    ("+timescale+UNIT/PREC", "--timescale UNIT/PREC", ALL),
    ("-g1995, -g2001, -g2001-noconfig, -g2005", "--std 1364-1995 / 1364-2001 / 1364-2005 (iverilog)", ALL),
    ("-g2005-sv, -g2009, -g2012", "--std 1800-2005 / 1800-2009 / 1800-2012 (iverilog)", ALL),
    ("+libext+EXT+..., -Y EXT", "--lib-ext (each extension)", DESIGN),
    ("-l FILE", "--lib-file FILE", DESIGN),
    ("-sNAME", "--top NAME", DESIGN),
    ("-gspecify, -gno-specify", "--specify / --no-specify", DESIGN),
    ("-gno-strict-declaration", "--relaxed-declaration-order (iverilog; also -gno-strict-net-var-declaration and -gno-strict-parameter-declaration)", DESIGN),
    ("-E", "talos preprocess (iverilog)", RUN | CHECK),
    ("-o FILE", "ignored (iverilog output file); with -E: --output", RUN | CHECK),
    ("other -g*, -W*, -V, -i, -u, -Mall=*", "ignored (iverilog)", RUN | CHECK),
    ("-Tmin, -Ttyp, -Tmax", "--delay-select min / typ / max (iverilog)", DESIGN),
    ("-p X, -N X", "ignored with their value (iverilog)", RUN | CHECK),
    ("-M DIR, -MDIR", "--vpi-dir DIR (vvp)", RUN),
    ("-m NAME, -mNAME", "--vpi-module NAME (vvp)", RUN),
    ("+ntb_random_seed=N", "--seed N", RUN),
    ("-fst", "--fst", RUN),
    ("-sv_lib NAME, --sv_lib NAME", "--sv-lib NAME (Questa / Xcelium)", RUN),
    ("-sv_root DIR", "--sv-root DIR", RUN),
    ("-sv_liblist FILE", "--sv-liblist FILE", RUN),
    ("-dpiheader FILE", "--dpi-header FILE", RUN | CHECK),
    ("--any_option", "--any-option (underscores in long options become hyphens)", ALL),
];

/// short options whose value may be attached (`-DNAME`, `-I/dir`, ...)
const ATTACHED: &[(&str, Act)] = &[
    ("-D", Act::Define),
    ("-I", Act::Include),
    ("-y", Act::LibDir),
    ("-Y", Act::LibExt),
    ("-v", Act::LibFile),
    ("-l", Act::LibFile),
    ("-P", Act::Param),
    ("-s", Act::Top),
    ("-M", Act::VpiDir),
    ("-m", Act::VpiModule),
    ("-T", Act::DelaySelect),
];

fn find(name: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|sp| sp.names.contains(&name))
}

/// parse "1ns/1ps"
pub fn parse_timescale(s: &str) -> Result<(i32, i32), String> {
    let mut it = s.splitn(2, '/');
    let u = it.next().and_then(crate::lexer::time_exp);
    let p = it.next().and_then(crate::lexer::time_exp);
    match (u, p) {
        (Some(u), Some(p)) if p <= u => Ok((u, p)),
        _ => Err(format!("invalid timescale '{}' (expected UNIT/PRECISION, e.g. 1ns/1ps)", s)),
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
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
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

/// optimal string alignment distance
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + c);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[a.len()][b.len()]
}

/// the closest of `cands` to `word`, if close enough to be a likely typo
pub fn suggest<'a>(word: &str, cands: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let core = word.trim_start_matches('-');
    let first = core.chars().next();
    // closest first; on a tie, one with the same first letter
    let mut best: Option<((usize, bool), &str)> = None;
    for c in cands {
        let key = (distance(word, c), c.trim_start_matches('-').chars().next() != first);
        if best.map_or(true, |(bk, _)| key < bk) {
            best = Some((key, c));
        }
    }
    best.filter(|&((d, _), _)| d <= 2 && d < core.chars().count().max(2)).map(|(_, c)| c)
}

fn unknown_option(a: &str) -> String {
    let name = a.split('=').next().unwrap_or(a);
    let long = name.starts_with("--");
    let cands = SPECS.iter().flat_map(|sp| sp.names.iter().copied()).filter(|n| !long || n.starts_with("--"));
    match suggest(name, cands) {
        Some(c) => format!("unknown option '{}' (did you mean '{}'?)", name, c),
        None => format!("unknown option '{}'", name),
    }
}

fn add_top(o: &mut Opts, t: &str) {
    o.top = Some(match &o.top {
        Some(p) => format!("{},{}", p, t),
        None => t.to_string(),
    })
}

fn define(o: &mut Opts, d: &str) {
    let mut it = d.splitn(2, '=');
    o.defines.push((it.next().unwrap().to_string(), it.next().unwrap_or("1").to_string()));
}

fn number(opt: &str, v: &str) -> Result<u64, String> {
    v.parse().map_err(|_| format!("invalid value '{}' for '{}' (expected a non-negative integer)", v, opt))
}

/// apply one option (`opt` is the spelling used, for messages)
fn apply(o: &mut Opts, act: Act, opt: &str, v: String) -> Result<(), CliErr> {
    match act {
        Act::Include => o.incdirs.push(PathBuf::from(v)),
        Act::Define => define(o, &v),
        Act::LibDir => o.libdirs.push(PathBuf::from(v)),
        Act::LibFile => o.libfiles.push(PathBuf::from(v)),
        Act::LibExt => o.libexts.push(v),
        Act::LibMap => o.libmaps.push(PathBuf::from(v)),
        Act::Top => add_top(o, &v),
        Act::Param => match v.split_once('=') {
            Some((n, x)) if !n.is_empty() => o.params.push((n.to_string(), x.to_string())),
            _ => return Err(format!("'{}' needs NAME=VALUE, got '{}'", opt, v).into()),
        },
        Act::Timescale => o.timescale = Some(parse_timescale(&v)?),
        Act::Std | Act::StdV => {
            if crate::lexer::Std::parse(&v).is_none() {
                return Err(format!("invalid value '{}' for '{}' (expected 1364-1995, 1364-2001, 1364-2005, 1800-2005 ... 1800-2023, or a short form such as 2005, sv2017)", v, opt).into());
            }
            if matches!(act, Act::Std) { o.std = Some(v) } else { o.std_v = Some(v) }
        }
        Act::MaxTime => o.max_time = Some(number(opt, &v)?),
        Act::Lint => o.lint = true,
        Act::NoLint => {
            o.lint = true;
            o.no_lint.extend(v.split(',').map(|x| x.to_string()));
        }
        Act::LintError => {
            o.lint = true;
            o.lint_error = true;
        }
        Act::MaxErrors => o.max_errors = number(opt, &v)?,
        Act::MaxDeltas => o.max_deltas = number(opt, &v)?,
        Act::Seed => {
            let n = number(opt, &v)?;
            o.plusargs.push(format!("ntb_random_seed={}", n));
        }
        Act::Stats => o.stats = true,
        Act::ErrorExit => o.error_exit = true,
        Act::Jit => o.jit = Some(true),
        Act::NoJit => o.jit = Some(false),
        Act::TwoState => o.two_state = true,
        Act::JitReport => o.jit_report = true,
        Act::Fst => o.fst = true,
        Act::Wave => o.wave = Some(v),
        Act::WaveScope => o.wave_scopes.push(v),
        Act::WaveDepth => o.wave_depth = Some(number(opt, &v)?),
        Act::Specify => o.specify = true,
        Act::NoSpecify => o.specify = false,
        Act::RelaxedOrder => o.relaxed_order = true,
        Act::DelaySelect => {
            o.mtm = match v.as_str() {
                "min" => 0,
                "typ" => 1,
                "max" => 2,
                _ => return Err(CliErr::Usage(format!("bad --delay-select value '{}' (min, typ or max)", v))),
            }
        }
        Act::Coverage => o.coverage = true,
        Act::CodeCoverage => o.code_coverage = true,
        Act::CoverageDb => o.coverage_db = Some(v),
        Act::CoverageReport => o.coverage_file = Some(v),
        Act::Vpi => {
            // PATH:ENTRY (the entry point is a C identifier)
            match v.rsplit_once(':') {
                Some((p, e)) if !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !e.chars().next().unwrap().is_ascii_digit() => o.vpi_mods.push((p.to_string(), Some(e.to_string()))),
                _ => o.vpi_mods.push((v, None)),
            }
        }
        Act::VpiDir => o.vpi_dirs.push(PathBuf::from(v)),
        Act::VpiModule => o.vpi_mods.push((v, None)),
        Act::SvLib => o.sv_libs.push(v),
        Act::SvRoot => o.sv_roots.push(PathBuf::from(v)),
        Act::SvLiblist => {
            // a bootstrap file: library names, one per line (#! lines are comments)
            let text = std::fs::read_to_string(&v).map_err(|e| format!("{}: {}", v, e))?;
            for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                o.sv_libs.push(l.to_string());
            }
        }
        Act::UvmDpi => o.uvm_dpi = true,
        Act::DpiHeader => o.dpi_header = Some(v),
        Act::Output => o.out = Some(v),
        Act::Preprocess => o.cmd = Cmd::Preprocess,
        Act::Help => return Err(CliErr::Help),
        Act::Ignore | Act::IgnoreValue | Act::Doc | Act::File => {}
    }
    Ok(())
}

/// parse the arguments of `talos CMD`
pub fn parse(cmd: Cmd, args: &[String]) -> Result<Opts, CliErr> {
    let mut o = Opts::new(cmd);
    let mut args: Vec<String> = args.to_vec();
    o.argc_given = args.len();
    // positions of command-file options and their values (dropped from o.argv)
    let mut file_opts: Vec<usize> = Vec::new();
    let mut i = 0;
    let mut nfiles = 0;
    let mut only_files = false;
    while i < args.len() {
        let a = args[i].clone();
        let at = i;
        i += 1;
        if only_files || a == "-" || a == "+" || !(a.starts_with('-') || a.starts_with('+')) {
            o.files.push(PathBuf::from(a));
            continue;
        }
        if a == "--" {
            only_files = true;
            continue;
        }
        // the option's table entry and an inline value (--opt=VALUE, -sv_lib=X)
        let mut hit: Option<(&Spec, String, Option<String>)> = None;
        if let Some(body) = a.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            let name = format!("--{}", name.replace('_', "-"));
            match find(&name) {
                Some(sp) => hit = Some((sp, name, inline)),
                None => return Err(unknown_option(&a).into()),
            }
        } else if a.starts_with('-') {
            if let Some(sp) = find(&a) {
                hit = Some((sp, a.clone(), None));
            } else if let Some((n, v)) = a.split_once('=').filter(|(n, _)| n.len() > 2) {
                if let Some(sp) = find(n).filter(|sp| sp.val) {
                    hit = Some((sp, n.to_string(), Some(v.to_string())));
                }
            }
        }
        if let Some((sp, name, inline)) = hit {
            let v = if sp.val {
                match inline {
                    Some(v) => v,
                    None => {
                        let meta = sp.disp.rsplit(' ').next().filter(|m| sp.grp != Grp::Compat && !m.starts_with('-')).unwrap_or("VALUE");
                        let v = args.get(i).cloned().ok_or_else(|| format!("option '{}' needs a value ({})", name, meta))?;
                        i += 1;
                        v
                    }
                }
            } else {
                if inline.is_some() {
                    return Err(format!("option '{}' takes no value", name).into());
                }
                String::new()
            };
            if sp.act == Act::File {
                nfiles += 1;
                if nfiles > 64 {
                    return Err("command files nested too deeply".to_string().into());
                }
                file_opts.extend(at..i);
                let more = read_cmdfile(&v)?;
                // splice the command file's arguments in place
                args.splice(i..i, more);
            } else {
                apply(&mut o, sp.act, &name, v)?;
            }
            continue;
        }
        if let Some(r) = a.strip_prefix('+') {
            if let Some(r) = r.strip_prefix("incdir+") {
                o.incdirs.extend(r.split('+').filter(|x| !x.is_empty()).map(PathBuf::from));
            } else if let Some(r) = r.strip_prefix("define+") {
                for d in r.split('+').filter(|x| !x.is_empty()) {
                    define(&mut o, d);
                }
            } else if let Some(r) = r.strip_prefix("libext+") {
                o.libexts.extend(r.split('+').filter(|x| !x.is_empty()).map(|x| x.to_string()));
            } else if let Some(t) = r.strip_prefix("timescale+") {
                o.timescale = Some(parse_timescale(t)?);
            } else {
                o.plusargs.push(r.to_string());
            }
            continue;
        }
        // single-dash forms: iverilog -gYEAR, -Mall=... (iverilog
        // dependencies), attached values, other iverilog -g* / -W*
        if let Some((_, v)) = GEN_STD.iter().find(|(g, _)| *g == a) {
            o.std = Some(v.to_string());
            continue;
        }
        if a.starts_with("-Mall") {
            continue;
        }
        if let Some((p, act)) = ATTACHED.iter().find(|(p, _)| a.len() > 2 && a.starts_with(p)) {
            apply(&mut o, *act, p, a[p.len()..].to_string())?;
            continue;
        }
        if a.starts_with("-g") || a.starts_with("-W") {
            continue;
        }
        return Err(unknown_option(&a).into());
    }
    if o.files.is_empty() {
        return Err(format!("no input files\nusage: talos {} [OPTIONS] FILES...", o.cmd.name()).into());
    }
    if o.libexts.is_empty() {
        o.libexts = vec![".v".into(), ".sv".into()];
    }
    // (its extra elaboration is not for a simulation)
    o.lint &= cmd == Cmd::Check;
    if o.wave.is_none() && (!o.wave_scopes.is_empty() || o.wave_depth.is_some()) {
        return Err("--wave-scope and --wave-depth need --wave FILE".to_string().into());
    }
    if o.jit == Some(false) {
        if o.two_state {
            return Err("--two-state needs the JIT; drop --no-jit".to_string().into());
        }
        if o.jit_report {
            return Err("--jit-report needs the JIT; drop --no-jit".to_string().into());
        }
    }
    o.argv = args.into_iter().enumerate().filter(|(j, _)| !file_opts.contains(j)).map(|(_, a)| a).collect();
    Ok(o)
}

impl Opts {
    /// whether to install the JIT: on unless --no-jit
    pub fn use_jit(&self) -> bool {
        self.jit.unwrap_or(true)
    }
}

/// print a usage error and return the exit code
pub fn usage_error(cmd: &str, msg: &str) -> i32 {
    eprintln!("talos: {}", msg);
    let c = if cmd.is_empty() { String::new() } else { format!("{} ", cmd) };
    eprintln!("Try 'talos {}--help' for more information.", c);
    EXIT_USAGE
}

// ------------------------------------------------------------------ help

pub const EXIT_CODES: &str = "Exit status:
  0  success
  1  error: syntax or elaboration error, run-time error, $fatal, a VPI module
     or DPI library that cannot be loaded, an output file that cannot be
     written ($error and failed assertions are reported but change the
     exit status only with --error-exit)
  2  usage error: unknown command or option, missing or invalid option
     value, no input files
  130, 143  stopped by SIGINT (Ctrl-C) or SIGTERM
";

pub fn main_help() -> String {
    format!(
        "talos {} - a SystemVerilog simulator

Usage:
  talos run [OPTIONS] FILES...         elaborate and simulate
  talos FILES... [OPTIONS]             same as 'talos run'
  talos check [OPTIONS] FILES...       parse and elaborate only
  talos preprocess [OPTIONS] FILES...  print the preprocessed source
  talos dpi-header [OPTIONS] FILES...  write the C prototypes of the DPI
                                       imports and exports
  talos cov merge [-o OUT] DB...       merge functional coverage databases
  talos cov report [-o OUT] DB...      report on coverage databases
  talos help [COMMAND|env]             help on a command, or on the
                                       environment variables
  talos version                        print the version (also --version, -V)

Run 'talos COMMAND --help' for the options of a command.

Example:
  talos run -I rtl -D SIM=1 --top tb rtl/*.sv tb.sv +VERBOSE

{}",
        env!("CARGO_PKG_VERSION"),
        EXIT_CODES
    )
}

fn wrap_entry(out: &mut String, left: &str, help: &str) {
    const COL: usize = 30;
    const WIDTH: usize = 79;
    // the help text, filled to WIDTH
    let mut lines = vec![String::new()];
    for w in help.split_whitespace() {
        let l = lines.last_mut().unwrap();
        if !l.is_empty() && COL + l.len() + 1 + w.len() > WIDTH {
            lines.push(w.to_string());
        } else {
            if !l.is_empty() {
                l.push(' ');
            }
            l.push_str(w);
        }
    }
    if left.len() + 3 <= COL {
        out.push_str(&format!("  {:<w$}{}\n", left, lines[0], w = COL - 2));
    } else {
        out.push_str(&format!("  {}\n{:w$}{}\n", left, "", lines[0], w = COL));
    }
    for l in &lines[1..] {
        out.push_str(&format!("{:w$}{}\n", "", l, w = COL));
    }
}

pub fn cmd_help(cmd: Cmd) -> String {
    let bit = cmd.bit();
    let mut out = match cmd {
        Cmd::Run => "Usage: talos run [OPTIONS] FILES...
       talos FILES... [OPTIONS]

Elaborate the design and simulate it. Options and files may be mixed;
every valued long option is written --opt VALUE or --opt=VALUE.
",
        Cmd::Check => "Usage: talos check [OPTIONS] FILES...

Parse and elaborate the design without simulating it; exit status 1 on an
error. Every option of 'talos run' is accepted (those that only affect the
simulation are ignored), so the same command line can be used for both.
",
        Cmd::Preprocess => "Usage: talos preprocess [OPTIONS] FILES...

Print the preprocessed source (macros expanded, `include files inserted,
conditional sections resolved), one line per source line, with `line
directives where the source file or line changes. Every option of 'talos
run' is accepted; the ones not listed below are ignored. 'talos run -E' is
the same command (iverilog).
",
        Cmd::DpiHeader => "Usage: talos dpi-header [OPTIONS] FILES... [-o OUT]

Elaborate the design and write a C header with the prototypes of its
DPI-C imports (to be implemented in C) and exports (callable from C);
it includes \"svdpi.h\" (contrib/dpi). Every option of 'talos run' is
accepted; the ones not listed below are ignored.
",
    }
    .to_string();
    for (g, title) in GROUPS {
        let items: Vec<&Spec> = SPECS.iter().filter(|sp| sp.grp == g && sp.cmds & bit != 0).collect();
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("\n{}:\n", title));
        for sp in items {
            wrap_entry(&mut out, sp.disp, sp.help);
        }
    }
    let compat: Vec<_> = COMPAT.iter().filter(|c| c.2 & bit != 0).collect();
    if !compat.is_empty() {
        out.push_str("\nCompatibility aliases (iverilog / vvp / Questa / Xcelium spellings):\n");
        for (spell, meaning, _) in compat {
            wrap_entry(&mut out, spell, meaning);
        }
    }
    out.push('\n');
    out.push_str(EXIT_CODES);
    if cmd == Cmd::Run {
        out.push_str("\nSee also 'talos help env' for the environment variables.\n");
    }
    out
}

pub const COV_HELP: &str = "Usage: talos cov merge [-o OUT] DB...
       talos cov report [-o OUT] DB...

Functional coverage databases, as saved by 'talos run --coverage-db FILE'
or $set_coverage_db_name:
  merge    merge the databases into one (to stdout, or to OUT)
  report   print the coverage report of the merged databases

Options:
  -o, --output OUT            write to OUT instead of stdout
  -h, --help                  print this help

Exit status: 0 success, 1 a database cannot be read or OUT written,
2 usage error.
";

pub const ENV_HELP: &str = "Environment variables

General:
  CC                  C compiler used to build the stubs of DPI-C exports
                      where they are not generated directly (default cc)
  TALOS_DPI_EXPORT_CC=1  compile the stubs of DPI-C exports with the C compiler
                      instead of writing them directly (x86-64 Linux)
  CXX                 C++ compiler used by --uvm-dpi (default c++)
  UVM_HOME            UVM installation used by --uvm-dpi when the UVM
                      sources are not among the files and include directories
  TALOS_CACHE_DIR     where --uvm-dpi keeps the libraries it builds (default
                      $XDG_CACHE_HOME/talos or ~/.cache/talos)
  $(VAR), ${VAR}      expanded in command files (-f FILE)

Debugging aids:
  TALOS_PP            print the preprocessed token stream (file:line: tokens)
                      to stderr before parsing ('talos preprocess' prints
                      re-readable source)
  TALOS_TRACE_CALLS   print every function and task call of the interpreter
  TALOS_RAND_DEBUG    print constraint solver statistics for randomize()

JIT debugging and tuning (not with --no-jit; for developers, may change):
  TALOS_JIT_TIME      print JIT compilation times to stderr
  TALOS_JIT_DUMP=NAME print the Cranelift IR and disassembly of the compiled
                      function NAME to stderr
  TALOS_JIT_PERFMAP   write /tmp/perf-PID.map for perf; with the value 'bin'
                      also write each function's code to
                      /tmp/jit-PID-NAME.bin
  TALOS_JIT_CHUNK=N   split large compilation units into chunks of at most
                      N processes (default 32)
  TALOS_JIT_LAZY=N    calls interpreted before a lazily compiled function is
                      compiled (default 16)
  TALOS_JIT_RESPEC=N  entries of a unit's general 4-state version before it
                      is specialized (default 256)
  TALOS_JIT_NOOPS     do not compile statements of thread code (initial
                      blocks, tasks): only static processes are compiled
";
