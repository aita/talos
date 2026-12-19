//! Helpers shared by the xtask commands: paths, tool lookup, running
//! processes with their output in a file, CSV reading.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// the repository root (the parent of the xtask crate)
pub fn repo_root() -> PathBuf {
    let m = Path::new(env!("CARGO_MANIFEST_DIR"));
    m.parent().unwrap_or(m).to_path_buf()
}

/// the path of an executable found in PATH (like `command -v`)
pub fn which(tool: &str) -> Option<PathBuf> {
    if tool.contains('/') {
        let p = PathBuf::from(tool);
        return is_exec(&p).then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(tool))
        .find(|p| is_exec(p))
}

fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

pub fn nproc() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

/// run `cmd` with stdout and stderr (interleaved) written to `log`;
/// returns whether it exited with status 0
pub fn run_logged(cmd: &mut Command, log: &Path) -> bool {
    let f = match File::create(log) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("xtask: cannot create {}: {e}", log.display());
            return false;
        }
    };
    let f2 = match f.try_clone() {
        Ok(f) => f,
        Err(_) => return false,
    };
    match cmd.stdin(Stdio::null()).stdout(f).stderr(f2).status() {
        Ok(s) => s.success(),
        Err(e) => {
            let _ = std::fs::write(log, format!("cannot run {:?}: {e}\n", cmd.get_program()));
            false
        }
    }
}

/// a file's text (lossy UTF-8), or "" if it cannot be read
pub fn read_lossy(p: &Path) -> String {
    std::fs::read(p)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// RFC 4180 CSV: rows of fields (quoted fields may hold commas, quotes as
/// "" and newlines)
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// CSV rows as (column name -> value) maps, using the first row as header
pub fn csv_records(text: &str) -> Vec<std::collections::HashMap<String, String>> {
    let mut rows = parse_csv(text).into_iter();
    let Some(head) = rows.next() else {
        return Vec::new();
    };
    rows.map(|r| head.iter().cloned().zip(r).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv() {
        let r = parse_csv("a,b\r\n\"x,1\",\"say \"\"hi\"\"\nthere\"\n,\n");
        assert_eq!(
            r,
            vec![
                vec!["a", "b"],
                vec!["x,1", "say \"hi\"\nthere"],
                vec!["", ""]
            ]
        );
        let m = csv_records("test,result\nt1,pass\n");
        assert_eq!(m[0]["result"], "pass");
    }
}
