//! Helpers shared by the external-suite runners (`sv-tests`, `ivtest`):
//! running a process with a timeout, a thread pool, CSV output, a small
//! regular-expression matcher for `--filter`, a JSON reader and the Python
//! text rules (whitespace, line splitting, `repr`) the runners' output
//! columns follow. Not a subcommand.

pub mod json;
pub mod proc;
pub mod regex;
pub mod text;

use std::path::{Path, PathBuf};

/// `f` applied to every item on `jobs` threads; results in item order
pub fn par_map<T: Sync, R: Send>(items: &[T], jobs: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1).min(items.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= items.len() {
                    break;
                }
                let r = f(&items[i]);
                out.lock().unwrap()[i] = Some(r);
            });
        }
    });
    out.into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.expect("worker result"))
        .collect()
}

/// one CSV field as Python's csv module writes it (QUOTE_MINIMAL)
fn csv_field(out: &mut String, f: &str) {
    if f.contains([',', '"', '\r', '\n']) {
        out.push('"');
        out.push_str(&f.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(f);
    }
}

/// CSV text with `\r\n` line ends (like Python's csv.writer)
pub fn csv_text<S: AsRef<str>>(head: &[&str], rows: &[Vec<S>]) -> String {
    let mut out = String::new();
    let mut line = |fields: &mut dyn Iterator<Item = &str>| {
        for (i, f) in fields.enumerate() {
            if i > 0 {
                out.push(',');
            }
            csv_field(&mut out, f);
        }
        out.push_str("\r\n");
    };
    line(&mut head.iter().copied());
    for r in rows {
        line(&mut r.iter().map(|s| s.as_ref()));
    }
    out
}

/// an absolute form of `p` (relative to the current directory), without
/// resolving symbolic links, `.` and `..` removed (like os.path.abspath)
pub fn abspath(p: &Path) -> PathBuf {
    let base = if p.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir().unwrap_or_default()
    };
    let mut out = PathBuf::from("/");
    for c in base.join(p).components() {
        use std::path::Component::*;
        match c {
            Normal(x) => out.push(x),
            ParentDir => {
                out.pop();
            }
            _ => {}
        }
    }
    out
}

/// the extension of a path's file name, with its dot ("" if none; a
/// leading dot does not start an extension), like os.path.splitext
pub fn extension(p: &str) -> &str {
    let name = &p[p.rfind('/').map_or(0, |i| i + 1)..];
    let lead = name.len() - name.trim_start_matches('.').len();
    match name.rfind('.') {
        Some(i) if i >= lead => &name[i..],
        _ => "",
    }
}

/// a fresh private directory below $TMPDIR (or /tmp) named PREFIX...
pub fn make_temp_dir(prefix: &str) -> std::io::Result<PathBuf> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    loop {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let d = base.join(format!("{prefix}{}_{n}_{t:x}", std::process::id()));
        match std::fs::create_dir(&d) {
            Ok(()) => {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
                return Ok(d);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// items in decreasing count order, ties in order of first appearance
/// (collections.Counter.most_common)
pub fn most_common<'a>(it: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut v: Vec<(&str, usize)> = Vec::new();
    for k in it {
        match v.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 += 1,
            None => v.push((k, 1)),
        }
    }
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

/// options common to the runners: `--name VALUE` or `--name=VALUE`
pub struct Args<'a> {
    args: &'a [String],
    i: usize,
}

impl<'a> Args<'a> {
    pub fn new(args: &'a [String]) -> Self {
        Args { args, i: 0 }
    }

    /// the next argument, or None at the end
    pub fn next(&mut self) -> Option<&'a str> {
        let a = self.args.get(self.i)?;
        self.i += 1;
        Some(a)
    }

    /// the value of option `opt` (just returned by next(), possibly with
    /// an inline `=VALUE`)
    pub fn value(&mut self, opt: &str, inline: Option<&'a str>) -> Result<&'a str, String> {
        if let Some(v) = inline {
            return Ok(v);
        }
        self.next()
            .ok_or_else(|| format!("argument {opt}: expected one argument"))
    }
}

/// splits `--name=value` into (`--name`, Some(value))
pub fn split_opt(a: &str) -> (&str, Option<&str>) {
    match a.split_once('=') {
        Some((k, v)) if k.starts_with("--") => (k, Some(v)),
        _ => (a, None),
    }
}

/// a positive integer option value
pub fn int_arg(opt: &str, v: &str) -> Result<u64, String> {
    v.trim()
        .parse()
        .map_err(|_| format!("argument {opt}: invalid int value: '{v}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(extension("a/b.sv"), ".sv");
        assert_eq!(extension("a.b/c"), "");
        assert_eq!(extension(".sv"), "");
        assert_eq!(extension("..x.v"), ".v");
        let t = csv_text(&["a", "b"], &[vec!["x,y", "q\"z"], vec!["", "p"]]);
        assert_eq!(t, "a,b\r\n\"x,y\",\"q\"\"z\"\r\n,p\r\n");
        assert_eq!(
            most_common(["a", "b", "b", "c", "a", "d"].into_iter()),
            vec![("a", 2), ("b", 2), ("c", 1), ("d", 1)]
        );
        assert_eq!(par_map(&[1, 2, 3, 4, 5], 3, |x| x * 2), vec![2, 4, 6, 8, 10]);
        assert_eq!(abspath(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
    }
}
