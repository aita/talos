//! Python's text rules, so that the runners' CSV columns come out exactly
//! as the former Python runners wrote them: str.isspace / strip / split /
//! splitlines, the "utf-8, errors=ignore" and latin-1 decodings, universal
//! newlines and repr().

/// str.isspace() for one character
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// str.strip()
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// str.split() (no separator: runs of whitespace)
pub fn split_ws(s: &str) -> Vec<&str> {
    s.split(is_space).filter(|w| !w.is_empty()).collect()
}

/// str.splitlines()
pub fn splitlines(s: &str) -> Vec<&str> {
    let mut v = Vec::new();
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let brk = matches!(
            c,
            '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if brk {
            v.push(&s[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' {
                if let Some(&(j, '\n')) = it.peek() {
                    it.next();
                    end = j + 1;
                }
            }
            start = end;
        }
    }
    if start < s.len() {
        v.push(&s[start..]);
    }
    v
}

/// bytes.decode("utf-8", "ignore"): invalid sequences are dropped
pub fn utf8_ignore(b: &[u8]) -> String {
    let mut out = String::new();
    let mut rest = b;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let (ok, bad) = rest.split_at(e.valid_up_to());
                out.push_str(std::str::from_utf8(ok).unwrap());
                let skip = e.error_len().unwrap_or(bad.len());
                rest = &bad[skip..];
            }
        }
    }
}

/// bytes.decode("latin-1")
pub fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// a text file as Python's open() reads it (UTF-8, errors="ignore",
/// universal newlines: \r\n and \r become \n)
pub fn read_text(p: &std::path::Path) -> std::io::Result<String> {
    let s = utf8_ignore(&std::fs::read(p)?);
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}

/// the first `n` characters of `s` (s[:n])
pub fn prefix(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// str.isprintable() for one character (enough for the characters a
/// latin-1 or UTF-8 decoding produces in practice)
fn printable(c: char) -> bool {
    if c == ' ' {
        return true;
    }
    if c.is_control() || c.is_whitespace() || c == '\u{ad}' {
        return false;
    }
    // format characters and unassigned/private-use ranges commonly met
    !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e000}'..='\u{f8ff}' | '\u{fff9}'..='\u{fffb}')
}

/// repr() of a str
pub fn repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if printable(c) => out.push(c),
            c if (c as u32) < 0x100 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push(q);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_rules() {
        assert_eq!(strip("\x1c a b\x0c\n"), "a b");
        assert_eq!(split_ws(" a\tb  c\x1f"), vec!["a", "b", "c"]);
        assert_eq!(splitlines("a\r\nb\rc\x0bd\n\ne"), vec!["a", "b", "c", "d", "", "e"]);
        assert_eq!(splitlines("a\n"), vec!["a"]);
        assert_eq!(utf8_ignore(b"a\xffb\xe2\x82"), "ab");
        assert_eq!(latin1(b"a\xe9"), "a\u{e9}");
        assert_eq!(prefix("h\u{e9}llo", 2), "h\u{e9}");
        assert_eq!(repr("it's"), "\"it's\"");
        assert_eq!(repr("a'\"b"), "'a\\'\"b'");
        assert_eq!(repr("\x1b[0m\u{e9}\u{85}\u{a0}\t"), "'\\x1b[0m\u{e9}\\x85\\xa0\\t'");
    }
}
