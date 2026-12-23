//! Conditional compilation expressions of `` `ifdef ``, `` `ifndef `` and
//! `` `elsif `` (IEEE 1800-2023 22.6): macro names, which are true when the
//! macro is defined, combined with `!`, `&&`, `||`, `->`, `<->` and
//! parentheses.

/// nesting depth of an expression
const MAX_DEPTH: u32 = 200;

struct P<'a> {
    src: &'a [u8],
    i: usize,
    depth: u32,
    defined: &'a dyn Fn(&str) -> bool,
}

/// Evaluate the parenthesized expression at `at`, which may span lines. The
/// value and the position after the closing parenthesis, or the position and
/// message of an error.
pub fn eval(src: &[u8], at: usize, defined: &dyn Fn(&str) -> bool) -> Result<(bool, usize), (usize, String)> {
    let mut p = P { src, i: at, depth: 0, defined };
    let v = p.primary().map_err(|m| (p.i.min(src.len()), m))?;
    Ok((v, p.i))
}

impl P<'_> {
    /// skip white space, line continuations and comments
    fn ws(&mut self) {
        loop {
            let r = &self.src[self.i..];
            if r.first().is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            } else if r.starts_with(b"\\\n") {
                self.i += 2;
            } else if r.starts_with(b"\\\r\n") {
                self.i += 3;
            } else if r.starts_with(b"//") {
                self.i += r.iter().position(|&c| c == b'\n').unwrap_or(r.len());
            } else if r.starts_with(b"/*") {
                self.i += r.windows(2).skip(2).position(|w| w == b"*/").map_or(r.len(), |k| k + 4);
            } else {
                return;
            }
        }
    }

    fn op(&mut self, s: &str) -> bool {
        self.ws();
        let hit = self.src[self.i..].starts_with(s.as_bytes());
        if hit {
            self.i += s.len();
        }
        hit
    }

    // (-> and <-> have the lowest precedence and associate to the right)
    fn implication(&mut self) -> Result<bool, String> {
        let a = self.or()?;
        if self.op("->") {
            let b = self.nested(Self::implication)?;
            return Ok(!a || b);
        }
        if self.op("<->") {
            let b = self.nested(Self::implication)?;
            return Ok(a == b);
        }
        Ok(a)
    }

    fn or(&mut self) -> Result<bool, String> {
        let mut a = self.and()?;
        while self.op("||") {
            a |= self.and()?;
        }
        Ok(a)
    }

    fn and(&mut self) -> Result<bool, String> {
        let mut a = self.primary()?;
        while self.op("&&") {
            a &= self.primary()?;
        }
        Ok(a)
    }

    fn primary(&mut self) -> Result<bool, String> {
        if self.op("!") {
            return Ok(!self.nested(Self::primary)?);
        }
        if self.op("(") {
            let v = self.nested(Self::implication)?;
            if !self.op(")") {
                return Err(format!("expected an operator or ')' in a conditional compilation expression, got {}", self.found()));
            }
            return Ok(v);
        }
        let n = self.src[self.i..].iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$')).count();
        if n == 0 || self.src[self.i].is_ascii_digit() || self.src[self.i] == b'$' {
            return Err(format!("expected a macro name in a conditional compilation expression, got {}", self.found()));
        }
        let name = String::from_utf8_lossy(&self.src[self.i..self.i + n]).into_owned();
        self.i += n;
        Ok((self.defined)(&name))
    }

    fn nested(&mut self, f: fn(&mut Self) -> Result<bool, String>) -> Result<bool, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("conditional compilation expression nested too deeply".into());
        }
        let r = f(self);
        self.depth -= 1;
        r
    }

    /// the text at the current position, for a message
    fn found(&self) -> String {
        match String::from_utf8_lossy(&self.src[self.i..]).chars().next() {
            Some(c) => format!("'{}'", c),
            None => "the end of the text".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> Result<bool, String> {
        // (T and U are defined)
        eval(s.as_bytes(), 0, &|n| n == "T" || n == "U").map(|(v, e)| {
            assert_eq!(e, s.trim_end().len(), "{}", s);
            v
        }).map_err(|e| e.1)
    }

    #[test]
    fn values() {
        for t in ["(T)", "(!F)", "(T && !F)", "(F || T && U)", "(T || T && F)", "(F -> F)", "(F <-> G)", "(!(T && F))", "(!!T)", "(F -> T -> F)", "(F && T || U)", "( T /* c */ && // d\n U )", "(!F && T)", "(F <-> T <-> F)"] {
            assert_eq!(ev(t), Ok(true), "{}", t);
        }
        for t in ["(F)", "(!T)", "(T && F)", "(T -> F)", "(T <-> F)", "((F || T) && F)", "(!T || F)"] {
            assert_eq!(ev(t), Ok(false), "{}", t);
        }
        for t in ["()", "(T", "(T U)", "(T &&)", "(1)", "(T & U)", "(T == U)", "(`T)"] {
            assert!(ev(t).is_err(), "{}", t);
        }
        assert!(ev(&"(".repeat(100_000)).is_err());
    }
}
