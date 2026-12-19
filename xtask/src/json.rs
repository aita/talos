//! A minimal JSON value and writer (no parser: xtask only writes JSON).

use std::fmt::Write;

pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn str(s: impl Into<String>) -> Json {
        Json::Str(s.into())
    }

    pub fn int(n: usize) -> Json {
        Json::Int(n as i64)
    }

    pub fn obj() -> Obj {
        Obj(Vec::new())
    }

    pub fn strs<S: AsRef<str>>(v: &[S]) -> Json {
        Json::Arr(v.iter().map(|s| Json::str(s.as_ref())).collect())
    }

    /// pretty-printed with two-space indentation
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out.push('\n');
        out
    }

    fn write(&self, out: &mut String, ind: usize) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Json::Num(x) if x.is_finite() => {
                let _ = write!(out, "{x:.3}");
            }
            Json::Num(_) => out.push_str("null"),
            Json::Str(s) => quote(out, s),
            Json::Arr(v) if v.is_empty() => out.push_str("[]"),
            Json::Arr(v) => {
                out.push('[');
                for (i, x) in v.iter().enumerate() {
                    out.push_str(if i == 0 { "\n" } else { ",\n" });
                    pad(out, ind + 1);
                    x.write(out, ind + 1);
                }
                out.push('\n');
                pad(out, ind);
                out.push(']');
            }
            Json::Obj(v) if v.is_empty() => out.push_str("{}"),
            Json::Obj(v) => {
                out.push('{');
                for (i, (k, x)) in v.iter().enumerate() {
                    out.push_str(if i == 0 { "\n" } else { ",\n" });
                    pad(out, ind + 1);
                    quote(out, k);
                    out.push_str(": ");
                    x.write(out, ind + 1);
                }
                out.push('\n');
                pad(out, ind);
                out.push('}');
            }
        }
    }
}

/// builder for objects that keeps the key order
pub struct Obj(Vec<(String, Json)>);

impl Obj {
    pub fn with(mut self, k: &str, v: Json) -> Obj {
        self.0.push((k.to_string(), v));
        self
    }

    pub fn build(self) -> Json {
        Json::Obj(self.0)
    }
}

fn pad(out: &mut String, ind: usize) {
    for _ in 0..ind {
        out.push_str("  ");
    }
}

fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render() {
        let j = Json::obj()
            .with("a", Json::int(1))
            .with("s", Json::str("x\"y\n\u{1}"))
            .with("l", Json::Arr(vec![Json::Bool(true), Json::Num(1.5)]))
            .with("e", Json::Arr(vec![]))
            .build();
        assert_eq!(
            j.render(),
            "{\n  \"a\": 1,\n  \"s\": \"x\\\"y\\n\\u0001\",\n  \"l\": [\n    true,\n    1.500\n  ],\n  \"e\": []\n}\n"
        );
    }
}
