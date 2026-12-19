//! Differential fuzzers: `cargo xtask fuzz-jit` (the JIT against the
//! interpreter) and `cargo xtask fuzz-ref` (Talos against iverilog).
//!
//! Both generate a random design per seed with a deterministic PRNG
//! ([`rng`]), so a seed names a design for good (the generators are not
//! those of the earlier Python fuzzers: the same seed gives another design).
//! Seeds run in parallel (`-j N`), each in its own private directory below
//! a private work directory; a failing case is kept with `--keep`.
//!
//! The regression harness calls [`jit::run`] and [`reference::run`]
//! directly (`full` tier, fixed seed ranges).

pub mod jit;
pub mod reference;
mod ref_gen;
mod rng;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// options shared by both fuzzers
#[derive(Clone, Debug)]
pub struct Common {
    /// number of seeds and first seed
    pub n: u64,
    pub first: u64,
    /// seeds run in parallel
    pub jobs: usize,
    /// keep the files of failing cases
    pub keep: bool,
    /// work directory (default: a new private directory in $TMPDIR)
    pub dir: Option<PathBuf>,
    pub talos: PathBuf,
    /// timeout of one simulator run
    pub timeout: Duration,
    /// print the design of this seed instead of running anything
    pub emit: Option<u64>,
}

impl Common {
    pub fn new(n: u64, first: u64, timeout_s: u64) -> Common {
        let talos = std::env::var_os("TALOS")
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::util::repo_root().join("target/release/talos"));
        Common {
            n,
            first,
            jobs: crate::util::nproc(),
            keep: std::env::var_os("KEEP").is_some_and(|v| !v.is_empty()),
            dir: None,
            talos,
            timeout: Duration::from_secs(timeout_s),
            emit: None,
        }
    }

    /// parse one option or positional argument at `args[*i]` (advancing
    /// `*i` past its value); Ok(false) if it is not a common option
    pub fn parse(&mut self, args: &[String], i: &mut usize, npos: &mut usize) -> Result<bool, String> {
        let a = args[*i].as_str();
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i).cloned().ok_or_else(|| format!("{a} needs a value"))
        };
        let num = |s: String| -> Result<u64, String> {
            s.parse::<u64>().map_err(|_| format!("{a}: not a number: {s}"))
        };
        match a {
            "-j" | "--jobs" => self.jobs = num(value(i)?)?.max(1) as usize,
            "--keep" => self.keep = true,
            "--dir" => self.dir = Some(PathBuf::from(value(i)?)),
            "--talos" => self.talos = PathBuf::from(value(i)?),
            "--timeout" => self.timeout = Duration::from_secs(num(value(i)?)?.max(1)),
            "--emit" => self.emit = Some(num(value(i)?)?),
            _ if !a.starts_with('-') || a.parse::<i64>().is_ok() => {
                let v = a
                    .parse::<u64>()
                    .map_err(|_| format!("not a seed count or seed: {a}"))?;
                match *npos {
                    0 => self.n = v,
                    1 => self.first = v,
                    _ => return Err(format!("unexpected argument: {a}")),
                }
                *npos += 1;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

pub const COMMON_HELP: &str = "  N_SEEDS, FIRST_SEED   seeds FIRST_SEED .. FIRST_SEED + N_SEEDS - 1
  -j, --jobs N          seeds run in parallel (default: number of CPUs)
  --keep                keep the files of failing cases (env KEEP=1 too)
  --dir DIR             work directory (default: a new private directory
                        in $TMPDIR, removed at the end unless it holds
                        kept cases)
  --talos BIN           the talos binary (env TALOS; default
                        target/release/talos)
  --timeout S           timeout of one simulator run in seconds
  --emit SEED           print the design of SEED and exit
";

/// one failing case
#[derive(Debug)]
pub struct Failure {
    /// e.g. `seed-12` or `seed-12t:jit`
    pub name: String,
    /// the line printed for it
    pub line: String,
}

/// the result of a fuzzing run
#[derive(Debug, Default)]
pub struct Report {
    /// cases run (fuzz-ref: two designs per seed)
    pub cases: usize,
    pub passed: usize,
    pub skipped: usize,
    pub failures: Vec<Failure>,
}

/// the output of a simulator run
pub struct Output {
    /// exit status (None: killed by a signal or by the timeout)
    pub code: Option<i32>,
    pub timed_out: bool,
    /// stdout followed by stderr (lossy UTF-8)
    pub text: String,
}

/// run `cmd` with a timeout, capturing stdout and stderr
pub fn run_cmd(cmd: &mut Command, timeout: Duration) -> Output {
    let mut child = match cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return Output {
                code: None,
                timed_out: false,
                text: format!("cannot run {:?}: {e}", cmd.get_program()),
            }
        }
    };
    let reader = |p: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(mut p) = p {
                let _ = p.read_to_end(&mut b);
            }
            b
        })
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = Instant::now();
    let mut nap = Duration::from_millis(1);
    let (status, timed_out) = loop {
        match child.try_wait() {
            Ok(Some(s)) => break (Some(s), false),
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                break (child.wait().ok(), true);
            }
            Ok(None) => {
                std::thread::sleep(nap);
                nap = (nap * 2).min(Duration::from_millis(20));
            }
            Err(_) => break (None, false),
        }
    };
    let mut b = out.join().unwrap_or_default();
    b.extend(err.join().unwrap_or_default());
    Output {
        code: if timed_out { None } else { status.and_then(|s| s.code()) },
        timed_out,
        text: String::from_utf8_lossy(&b).into_owned(),
    }
}

/// an error unless every program of `progs` can be run
pub fn check_tools(progs: &[&Path]) -> Result<(), String> {
    for p in progs {
        if crate::util::which(&p.to_string_lossy()).is_none() {
            return Err(format!("{}: not found or not executable", p.display()));
        }
    }
    Ok(())
}

/// create directory `p` readable by the owner only; Ok(false) if it exists
pub fn private_dir(p: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(0o700).create(p) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && p.is_dir() => Ok(false),
        Err(e) => Err(e),
    }
}

/// the work directory: `dir` (created if needed) or a new private one in
/// $TMPDIR named after `prefix`
pub fn work_dir(dir: Option<&Path>, prefix: &str) -> Result<PathBuf, String> {
    if let Some(d) = dir {
        if let Some(p) = d.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(p).map_err(|e| format!("cannot create {}: {e}", p.display()))?;
        }
        private_dir(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
        return Ok(d.to_path_buf());
    }
    let tmp = std::env::temp_dir();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    for k in 0..1000u32 {
        let p = tmp.join(format!("{prefix}-{}-{:x}", std::process::id(), t.wrapping_add(k)));
        match private_dir(&p) {
            Ok(true) => return Ok(p),
            Ok(false) => continue,
            Err(e) => return Err(format!("cannot create {}: {e}", p.display())),
        }
    }
    Err(format!("cannot create a work directory in {}", tmp.display()))
}

/// run `f` on every job with `n` threads; `done` gets each result on the
/// calling thread, in job order
pub fn parallel<J: Sync, R: Send>(
    jobs: &[J],
    n: usize,
    f: impl Fn(&J) -> R + Sync,
    mut done: impl FnMut(usize, R),
) {
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel::<(usize, R)>();
    std::thread::scope(|s| {
        for _ in 0..n.clamp(1, jobs.len().max(1)) {
            let tx = tx.clone();
            let (next, f) = (&next, &f);
            s.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= jobs.len() {
                    break;
                }
                if tx.send((i, f(&jobs[i]))).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        let mut pending = std::collections::BTreeMap::new();
        let mut want = 0;
        for (i, r) in rx {
            pending.insert(i, r);
            while let Some(r) = pending.remove(&want) {
                done(want, r);
                want += 1;
            }
        }
    });
}

/// print a line to `log` and flush it (progress of a long run)
pub fn say(log: &mut dyn Write, line: &str) {
    let _ = writeln!(log, "{line}");
    let _ = log.flush();
}

/// parse the command line of a fuzzer: the common options into `common`,
/// the options named in `extra` (each with a value) returned in order;
/// Err(exit status) after --help or a usage error
pub fn parse_args(
    args: &[String],
    usage: &str,
    common: &mut Common,
    extra: &[&str],
) -> Result<Vec<(String, String)>, i32> {
    let mut i = 0;
    let mut npos = 0;
    let mut out = Vec::new();
    while i < args.len() {
        let a = args[i].as_str();
        if matches!(a, "-h" | "--help") {
            print!("{usage}");
            return Err(0);
        }
        let r = if extra.contains(&a) {
            i += 1;
            match args.get(i) {
                Some(v) => {
                    out.push((a.to_string(), v.clone()));
                    Ok(true)
                }
                None => Err(format!("{a} needs a value")),
            }
        } else {
            common.parse(args, &mut i, &mut npos)
        };
        match r {
            Ok(true) => i += 1,
            Ok(false) => {
                eprintln!("unknown option: {a}");
                eprint!("{usage}");
                return Err(2);
            }
            Err(e) => {
                eprintln!("{e}");
                return Err(2);
            }
        }
    }
    Ok(out)
}

/// the exit status of a fuzzing run: 1 on a mismatch, 2 on an error
pub fn status(r: Result<Report, String>) -> i32 {
    match r {
        Ok(r) => i32::from(!r.failures.is_empty()),
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}
