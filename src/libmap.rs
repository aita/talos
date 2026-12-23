//! Library map files (IEEE 1800-2017 33.3): which library the cells of a
//! source file belong to. A map file has `library` declarations, `include`
//! statements and configurations.

use std::path::{Component, Path, PathBuf};

struct Lib {
    name: String,
    /// absolute path patterns
    files: Vec<String>,
    incdirs: Vec<PathBuf>,
}

#[derive(Default)]
pub struct LibMap {
    libs: Vec<Lib>,
    /// the configurations of the map files: file name, text (everything
    /// else blank, so that the lines are those of the file)
    pub configs: Vec<(String, String)>,
}

/// the library of the files no map names
pub const WORK: &str = "work";

/// `p` made absolute from `dir`, without `.` and `..`
fn absolute(dir: &Path, p: &str) -> String {
    let mut out = PathBuf::new();
    let full = std::env::current_dir().unwrap_or_default().join(dir).join(p);
    for c in full.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    let mut s = out.display().to_string();
    if p.ends_with('/') {
        s.push('/');
    }
    s
}

/// a path component against a pattern with `*` and `?`
fn glob(p: &[u8], s: &[u8]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(b'*') => (0..=s.len()).any(|k| glob(&p[1..], &s[k..])),
        Some(b'?') => !s.is_empty() && glob(&p[1..], &s[1..]),
        Some(c) => s.first() == Some(c) && glob(&p[1..], &s[1..]),
    }
}

/// the same for a whole path; `...` stands for any directories
fn matches(p: &[&str], s: &[&str]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(&"...") => (0..=s.len()).any(|k| matches(&p[1..], &s[k..])),
        Some(c) => !s.is_empty() && glob(c.as_bytes(), s[0].as_bytes()) && matches(&p[1..], &s[1..]),
    }
}

/// how specific a pattern is (33.3.1.1): a file name, one with wildcards, a
/// directory
fn class(p: &str) -> usize {
    match p.rsplit('/').next().unwrap_or("") {
        "" | "..." => 2,
        n if n.contains(['*', '?']) => 1,
        _ => 0,
    }
}

impl LibMap {
    pub fn read(files: &[PathBuf]) -> Result<LibMap, String> {
        let mut m = LibMap::default();
        for f in files {
            m.read_file(f, 0)?;
        }
        Ok(m)
    }

    pub fn is_empty(&self) -> bool {
        self.libs.is_empty() && self.configs.is_empty()
    }

    /// the libraries in the order of their declarations
    pub fn order(&self) -> Vec<String> {
        let mut v: Vec<String> = self.libs.iter().map(|l| l.name.clone()).collect();
        if !v.iter().any(|n| n == WORK) {
            v.push(WORK.into());
        }
        v
    }

    fn read_file(&mut self, f: &Path, depth: usize) -> Result<(), String> {
        let name = f.display().to_string();
        let src = std::fs::read_to_string(f).map_err(|e| format!("{}: {}", name, e))?;
        if depth > 16 {
            return Err(format!("{}: include statements of library map files nested too deeply", name));
        }
        let dir = f.parent().unwrap_or(Path::new("")).to_path_buf();
        // words and `,` `;`, with their positions; `/*` starts a comment at
        // the start of a word only (`rtl/*.v` is a path)
        let b = src.as_bytes();
        let mut toks: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        let line = |at: usize| b[..at.min(b.len())].iter().filter(|&&c| c == b'\n').count() + 1;
        while i < b.len() {
            let st = i;
            if b[i].is_ascii_whitespace() {
                i += 1;
            } else if b[i..].starts_with(b"//") {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            } else if b[i..].starts_with(b"/*") {
                match src[i + 2..].find("*/") {
                    Some(k) => i += k + 4,
                    None => return Err(format!("{}:{}: unterminated comment", name, line(i))),
                }
            } else if matches!(b[i], b',' | b';') {
                i += 1;
                toks.push((st, i));
            } else if b[i] == b'"' {
                i += 1;
                while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
                    i += 1;
                }
                if b.get(i) != Some(&b'"') {
                    return Err(format!("{}:{}: unterminated string", name, line(st)));
                }
                i += 1;
                toks.push((st, i));
            } else {
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b',' | b';' | b'"') {
                    i += 1;
                }
                toks.push((st, i));
            }
        }
        let word = |k: usize| toks.get(k).map_or("", |&(a, z)| &src[a..z]);
        let path = |k: usize| word(k).trim_matches('"').to_string();
        let at = |k: usize| format!("{}:{}", name, line(toks.get(k).or(toks.last()).map_or(0, |t| t.0)));
        let is_path = |k: usize| !matches!(word(k), "" | "," | ";" | "-incdir");
        let mut blank: Vec<u8> = b.iter().map(|&c| if c == b'\n' { c } else { b' ' }).collect();
        let mut has_config = false;
        let mut k = 0;
        while k < toks.len() {
            match word(k) {
                ";" => k += 1,
                "include" => {
                    if !is_path(k + 1) || word(k + 2) != ";" {
                        return Err(format!("{}: expected `include file;`", at(k)));
                    }
                    self.read_file(Path::new(&absolute(&dir, &path(k + 1))), depth + 1)?;
                    k += 3;
                }
                "library" => {
                    let lib = path(k + 1);
                    let st = k;
                    let mut l = Lib { name: lib, files: vec![], incdirs: vec![] };
                    k += 2;
                    let mut inc = false;
                    loop {
                        if !is_path(k) {
                            return Err(format!("{}: expected `library name file, ... [-incdir directory, ...];`", at(st)));
                        }
                        let p = absolute(&dir, &path(k));
                        if inc {
                            l.incdirs.push(PathBuf::from(p));
                        } else {
                            l.files.push(p);
                        }
                        k += 1;
                        match word(k) {
                            "," => k += 1,
                            "-incdir" if !inc => {
                                inc = true;
                                k += 1;
                            }
                            ";" => break,
                            _ => return Err(format!("{}: expected ',' or ';' in a library declaration", at(k))),
                        }
                    }
                    k += 1;
                    match self.libs.iter_mut().find(|x| x.name == l.name) {
                        Some(x) => {
                            x.files.extend(l.files);
                            x.incdirs.extend(l.incdirs);
                        }
                        None => self.libs.push(l),
                    }
                }
                "config" => {
                    let st = k;
                    while k < toks.len() && word(k) != "endconfig" {
                        k += 1;
                    }
                    if k == toks.len() {
                        return Err(format!("{}: missing endconfig", at(st)));
                    }
                    // `endconfig : name`
                    if word(k + 1) == ":" {
                        k += 2;
                    } else if word(k + 1).starts_with(':') {
                        k += 1;
                    }
                    let (a, z) = (toks[st].0, toks[k.min(toks.len() - 1)].1);
                    blank[a..z].copy_from_slice(&b[a..z]);
                    has_config = true;
                    k += 1;
                }
                w if w.starts_with("endconfig:") => k += 1,
                w => return Err(format!("{}: unexpected '{}' in a library map file", at(k), w)),
            }
        }
        if has_config {
            self.configs.push((name, String::from_utf8_lossy(&blank).into_owned()));
        }
        Ok(())
    }

    fn lib_of(&self, file: &Path) -> Result<Option<&Lib>, String> {
        let f = absolute(Path::new(""), &file.display().to_string());
        let s: Vec<&str> = f.split('/').collect();
        let mut best: [Vec<&Lib>; 3] = Default::default();
        for l in &self.libs {
            for p in &l.files {
                let any = format!("{}*", p);
                let p = if p.ends_with('/') { &any } else { p };
                let pat: Vec<&str> = p.split('/').collect();
                let k = if any.len() == p.len() { 2 } else { class(p) };
                let hit = matches(&pat, &s) || (pat.last() == Some(&"...") && matches(&[&pat[..], &["*"]].concat(), &s));
                if hit && !best[k].iter().any(|x| x.name == l.name) {
                    best[k].push(l);
                }
            }
        }
        match best.iter().find(|v| !v.is_empty()) {
            Some(v) if v.len() > 1 => Err(format!("{}: in the libraries {} and {} of the library map", file.display(), v[0].name, v[1].name)),
            Some(v) => Ok(Some(v[0])),
            None => Ok(None),
        }
    }

    /// the library of a source file
    pub fn library(&self, file: &Path) -> Result<String, String> {
        Ok(self.lib_of(file)?.map_or(WORK, |l| &l.name).to_string())
    }

    /// the include directories of the library of a source file
    pub fn incdirs(&self, file: &Path) -> Result<Vec<PathBuf>, String> {
        Ok(self.lib_of(file)?.map(|l| l.incdirs.clone()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        let m = |p: &str, s: &str| matches(&p.split('/').collect::<Vec<_>>(), &s.split('/').collect::<Vec<_>>());
        assert!(m("/a/*.v", "/a/x.v") && !m("/a/*.v", "/a/b/x.v"));
        assert!(m("/a/.../x?.v", "/a/x1.v") && m("/a/.../x?.v", "/a/b/c/x1.v") && !m("/a/.../x?.v", "/b/x1.v"));
        assert_eq!((class("/a/x.v"), class("/a/*.v"), class("/a/")), (0, 1, 2));
        assert!(absolute(Path::new("/p/q"), "../r/*.v") == "/p/r/*.v" && absolute(Path::new("/p"), "./r/") == "/p/r/");
    }
}
