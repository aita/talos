//! Expected-failure lists: `tests/expected/NAME.txt`, one test per line as
//! `test-name  # reason`; blank lines and lines starting with `#` are
//! comments. A list that contains the line `# status: placeholder` has not
//! been filled in yet: the suite's results are then informational only.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Default)]
pub struct Expected {
    /// test name -> reason
    pub tests: BTreeMap<String, String>,
    /// the list says `# status: placeholder`
    pub placeholder: bool,
    /// the file exists
    pub exists: bool,
}

impl Expected {
    pub fn load(path: &Path) -> Expected {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut e = Expected::parse(&text);
                e.exists = true;
                e
            }
            Err(_) => Expected::default(),
        }
    }

    pub fn parse(text: &str) -> Expected {
        let mut e = Expected::default();
        for line in text.lines() {
            let t = line.trim();
            if let Some(c) = t.strip_prefix('#') {
                if c.trim() == "status: placeholder" {
                    e.placeholder = true;
                }
                continue;
            }
            let (name, reason) = match t.split_once('#') {
                Some((n, r)) => (n.trim(), r.trim()),
                None => (t, ""),
            };
            if !name.is_empty() {
                e.tests.insert(name.to_string(), reason.to_string());
            }
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse() {
        let e =
            Expected::parse("# header\n\nfoo   # x-dependent\nbar.jit\n  # status: placeholder\n");
        assert!(e.placeholder);
        assert_eq!(e.tests.len(), 2);
        assert_eq!(e.tests["foo"], "x-dependent");
        assert_eq!(e.tests["bar.jit"], "");
    }
}
