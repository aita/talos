//! The expressions of sv-tests' `:assert: EXPR` output lines. sv-tests'
//! log parser evaluates them with Python's eval(); this evaluates the
//! Python expression subset they use with Python semantics: int / float /
//! str / bool / None literals, `and or not`, comparisons (chained, `in`,
//! `not in`), `| ^ & << >> + - * / // % **` and unary `+ - ~`.
//! Integers are i128 (Python's are unbounded; larger values are errors).
//! Anything outside it (and any Python error: unknown names, type errors,
//! division by zero) is an error, which the log parser counts as false.

#[derive(Debug, Clone, PartialEq)]
enum V {
    None,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(V),
    Str(String),
    Name(String),
    Op(&'static str),
}

#[derive(Debug)]
enum E {
    Lit(V),
    /// a name (Python would look it up; here always a NameError)
    Name,
    Not(Box<E>),
    And(Box<E>, Box<E>),
    Or(Box<E>, Box<E>),
    Cmp(Box<E>, Vec<(&'static str, E)>),
    Bin(&'static str, Box<E>, Box<E>),
    Un(&'static str, Box<E>),
}

type R<T> = Result<T, ()>;

const OPS: [&str; 26] = [
    "**", "//", "<<", ">>", "<=", ">=", "==", "!=", "(", ")", "[", "]", ",", "+", "-", "*", "/", "%", "&", "|", "^", "~",
    "<", ">", ".", ":",
];

const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal",
    "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

fn number(s: &[char], i: &mut usize) -> R<V> {
    let st = *i;
    let take = |i: &mut usize, f: &dyn Fn(char) -> bool| {
        while *i < s.len() && (f(s[*i]) || s[*i] == '_') {
            *i += 1;
        }
    };
    let text = |a: usize, b: usize| -> String { s[a..b].iter().filter(|&&c| c != '_').collect() };
    if s[st] == '0' && st + 1 < s.len() && matches!(s[st + 1], 'x' | 'X' | 'o' | 'O' | 'b' | 'B') {
        let radix = match s[st + 1] {
            'x' | 'X' => 16,
            'o' | 'O' => 8,
            _ => 2,
        };
        *i += 2;
        take(i, &|c| c.is_ascii_alphanumeric());
        let v = i128::from_str_radix(&text(st + 2, *i), radix).map_err(|_| ())?;
        return Ok(V::Int(v));
    }
    take(i, &|c| c.is_ascii_digit());
    let mut float = false;
    if *i < s.len() && s[*i] == '.' {
        float = true;
        *i += 1;
        take(i, &|c| c.is_ascii_digit());
    }
    if *i < s.len() && matches!(s[*i], 'e' | 'E') {
        let save = *i;
        *i += 1;
        if *i < s.len() && matches!(s[*i], '+' | '-') {
            *i += 1;
        }
        if *i < s.len() && s[*i].is_ascii_digit() {
            float = true;
            take(i, &|c| c.is_ascii_digit());
        } else {
            *i = save;
        }
    }
    if *i < s.len() && (s[*i].is_alphanumeric() || s[*i] == '_') {
        return Err(()); // "invalid decimal literal"
    }
    let t = text(st, *i);
    if float {
        return t.parse().map(V::Float).map_err(|_| ());
    }
    // leading zeros are only allowed in 0, 00, ...
    if t.len() > 1 && t.starts_with('0') && t.chars().any(|c| c != '0') {
        return Err(());
    }
    t.parse().map(V::Int).map_err(|_| ())
}

fn string(s: &[char], i: &mut usize, raw: bool) -> R<String> {
    let q = s[*i];
    if s.get(*i + 1) == Some(&q) && s.get(*i + 2) == Some(&q) {
        return Err(()); // triple-quoted strings are not used
    }
    *i += 1;
    let mut out = String::new();
    loop {
        let c = *s.get(*i).ok_or(())?;
        *i += 1;
        if c == q {
            return Ok(out);
        }
        if c == '\n' {
            return Err(());
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = *s.get(*i).ok_or(())?;
        *i += 1;
        if raw {
            out.push('\\');
            out.push(e);
            continue;
        }
        let hex = |i: &mut usize, n: usize| -> R<char> {
            let h: String = s.get(*i..*i + n).ok_or(())?.iter().collect();
            *i += n;
            u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).ok_or(())
        };
        match e {
            '\n' => {}
            '\\' | '\'' | '"' => out.push(e),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'f' => out.push('\x0c'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\x0b'),
            'x' => out.push(hex(i, 2)?),
            'u' => out.push(hex(i, 4)?),
            'U' => out.push(hex(i, 8)?),
            '0'..='7' => {
                let mut v = e.to_digit(8).unwrap();
                for _ in 0..2 {
                    match s.get(*i).and_then(|c| c.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            *i += 1;
                        }
                        None => break,
                    }
                }
                out.push(char::from_u32(v).ok_or(())?);
            }
            'N' => return Err(()),
            e => {
                out.push('\\');
                out.push(e);
            }
        }
    }
}

fn tokens(src: &str) -> R<Vec<Tok>> {
    let s: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut v = Vec::new();
    while i < s.len() {
        let c = s[i];
        if c == ' ' || c == '\t' || c == '\x0c' {
            i += 1;
        } else if c == '#' {
            break;
        } else if c.is_ascii_digit() || (c == '.' && s.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            v.push(Tok::Num(number(&s, &mut i)?));
        } else if c == '\'' || c == '"' {
            let t = string(&s, &mut i, false)?;
            // adjacent literals concatenate
            if let Some(Tok::Str(p)) = v.last_mut() {
                p.push_str(&t);
            } else {
                v.push(Tok::Str(t));
            }
        } else if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < s.len() && (s[i].is_alphanumeric() || s[i] == '_') {
                i += 1;
            }
            let w: String = s[st..i].iter().collect();
            if i < s.len() && (s[i] == '\'' || s[i] == '"') {
                let raw = match w.to_ascii_lowercase().as_str() {
                    "r" => true,
                    "u" => false,
                    _ => return Err(()), // bytes / f-strings
                };
                let t = string(&s, &mut i, raw)?;
                if let Some(Tok::Str(p)) = v.last_mut() {
                    p.push_str(&t);
                } else {
                    v.push(Tok::Str(t));
                }
                continue;
            }
            v.push(Tok::Name(w));
        } else {
            let rest: String = s[i..s.len().min(i + 2)].iter().collect();
            let op = OPS.iter().find(|o| rest.starts_with(**o)).ok_or(())?;
            i += op.chars().count();
            v.push(Tok::Op(op));
        }
    }
    Ok(v)
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek_op(&self, op: &str) -> bool {
        matches!(self.t.get(self.i), Some(Tok::Op(o)) if *o == op)
    }

    fn peek_kw(&self, kw: &str) -> bool {
        matches!(self.t.get(self.i), Some(Tok::Name(n)) if n == kw)
    }

    fn or(&mut self) -> R<E> {
        let mut e = self.and()?;
        while self.peek_kw("or") {
            self.i += 1;
            e = E::Or(Box::new(e), Box::new(self.and()?));
        }
        Ok(e)
    }

    fn and(&mut self) -> R<E> {
        let mut e = self.not()?;
        while self.peek_kw("and") {
            self.i += 1;
            e = E::And(Box::new(e), Box::new(self.not()?));
        }
        Ok(e)
    }

    fn not(&mut self) -> R<E> {
        if self.peek_kw("not") {
            self.i += 1;
            return Ok(E::Not(Box::new(self.not()?)));
        }
        self.cmp()
    }

    fn cmp(&mut self) -> R<E> {
        let first = self.bin(0)?;
        let mut rest = Vec::new();
        loop {
            let op: &'static str = match self.t.get(self.i) {
                Some(Tok::Op(o)) if matches!(*o, "<" | ">" | "==" | ">=" | "<=" | "!=") => o,
                Some(Tok::Name(n)) if n == "in" => "in",
                Some(Tok::Name(n)) if n == "not" && matches!(self.t.get(self.i + 1), Some(Tok::Name(m)) if m == "in") => {
                    self.i += 1;
                    "not in"
                }
                Some(Tok::Name(n)) if n == "is" => return Err(()),
                _ => break,
            };
            self.i += 1;
            rest.push((op, self.bin(0)?));
        }
        Ok(if rest.is_empty() { first } else { E::Cmp(Box::new(first), rest) })
    }

    /// binary operators by precedence level: | ^ & (<< >>) (+ -) (* / // %)
    fn bin(&mut self, level: usize) -> R<E> {
        const LV: [&[&str]; 6] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*", "/", "//", "%"]];
        if level == LV.len() {
            return self.unary();
        }
        let mut e = self.bin(level + 1)?;
        while let Some(Tok::Op(o)) = self.t.get(self.i) {
            let Some(op) = LV[level].iter().find(|x| *x == o) else {
                break;
            };
            self.i += 1;
            e = E::Bin(op, Box::new(e), Box::new(self.bin(level + 1)?));
        }
        Ok(e)
    }

    fn unary(&mut self) -> R<E> {
        for op in ["+", "-", "~"] {
            if self.peek_op(op) {
                self.i += 1;
                return Ok(E::Un(op, Box::new(self.unary()?)));
            }
        }
        let base = self.atom()?;
        if self.peek_op("**") {
            self.i += 1;
            return Ok(E::Bin("**", Box::new(base), Box::new(self.unary()?)));
        }
        Ok(base)
    }

    fn atom(&mut self) -> R<E> {
        let t = self.t.get(self.i).cloned().ok_or(())?;
        self.i += 1;
        let e = match t {
            Tok::Num(v) => E::Lit(v),
            Tok::Str(s) => E::Lit(V::Str(s)),
            Tok::Name(n) => match n.as_str() {
                "True" => E::Lit(V::Bool(true)),
                "False" => E::Lit(V::Bool(false)),
                "None" => E::Lit(V::None),
                k if KEYWORDS.contains(&k) => return Err(()),
                _ => E::Name,
            },
            Tok::Op("(") => {
                let e = self.or()?;
                if !self.peek_op(")") {
                    return Err(()); // tuples, generator expressions: unsupported
                }
                self.i += 1;
                e
            }
            Tok::Op(_) => return Err(()),
        };
        // calls, subscripts, attributes: unsupported
        if self.peek_op("(") || self.peek_op("[") || self.peek_op(".") {
            return Err(());
        }
        Ok(e)
    }
}

fn truthy(v: &V) -> bool {
    match v {
        V::None => false,
        V::Bool(b) => *b,
        V::Int(n) => *n != 0,
        V::Float(x) => *x != 0.0,
        V::Str(s) => !s.is_empty(),
    }
}

/// a number as int (bools are ints) or float
enum N {
    I(i128),
    F(f64),
}

fn num(v: &V) -> Option<N> {
    match v {
        V::Bool(b) => Some(N::I(*b as i128)),
        V::Int(n) => Some(N::I(*n)),
        V::Float(x) => Some(N::F(*x)),
        _ => None,
    }
}

fn int_float_cmp(a: i128, b: f64) -> Option<std::cmp::Ordering> {
    if b.is_nan() {
        return None;
    }
    if b.is_infinite() {
        return Some(if b > 0.0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater });
    }
    let fl = b.floor();
    match (a as f64).partial_cmp(&fl) {
        // exact for the magnitudes met here
        Some(std::cmp::Ordering::Equal) if fl != b => Some(std::cmp::Ordering::Less),
        o => o,
    }
}

fn order(a: &V, b: &V) -> R<Option<std::cmp::Ordering>> {
    use N::*;
    match (num(a), num(b)) {
        (Some(I(x)), Some(I(y))) => Ok(Some(x.cmp(&y))),
        (Some(F(x)), Some(F(y))) => Ok(x.partial_cmp(&y)),
        (Some(I(x)), Some(F(y))) => Ok(int_float_cmp(x, y)),
        (Some(F(x)), Some(I(y))) => Ok(int_float_cmp(y, x).map(|o| o.reverse())),
        _ => match (a, b) {
            (V::Str(x), V::Str(y)) => Ok(Some(x.cmp(y))),
            _ => Err(()),
        },
    }
}

fn equal(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::None, V::None) => true,
        (V::Str(x), V::Str(y)) => x == y,
        _ if num(a).is_some() && num(b).is_some() => order(a, b) == Ok(Some(std::cmp::Ordering::Equal)),
        _ => false,
    }
}

fn compare(op: &str, a: &V, b: &V) -> R<bool> {
    use std::cmp::Ordering::*;
    Ok(match op {
        "==" => equal(a, b),
        "!=" => !equal(a, b),
        "in" | "not in" => match (a, b) {
            (V::Str(x), V::Str(y)) => y.contains(x.as_str()) == (op == "in"),
            _ => return Err(()),
        },
        _ => {
            let o = order(a, b)?;
            match op {
                "<" => o == Some(Less),
                ">" => o == Some(Greater),
                "<=" => matches!(o, Some(Less | Equal)),
                _ => matches!(o, Some(Greater | Equal)),
            }
        }
    })
}

fn floor_div(a: i128, b: i128) -> R<i128> {
    if b == 0 {
        return Err(());
    }
    let q = a.checked_div(b).ok_or(())?;
    Ok(if (a % b != 0) && ((a < 0) != (b < 0)) { q - 1 } else { q })
}

fn arith(op: &str, a: &V, b: &V) -> R<V> {
    use N::*;
    match (op, a, b) {
        ("+", V::Str(x), V::Str(y)) => return Ok(V::Str(format!("{x}{y}"))),
        ("*", V::Str(s), n) | ("*", n, V::Str(s)) => {
            if let Some(I(k)) = num(n) {
                return Ok(V::Str(s.repeat(k.clamp(0, 1 << 20) as usize)));
            }
            return Err(());
        }
        _ => {}
    }
    let (x, y) = (num(a).ok_or(())?, num(b).ok_or(())?);
    let f = |n: &N| match n {
        I(i) => *i as f64,
        F(v) => *v,
    };
    if let (I(x), I(y)) = (&x, &y) {
        let (x, y) = (*x, *y);
        return Ok(V::Int(match op {
            "+" => x.checked_add(y).ok_or(())?,
            "-" => x.checked_sub(y).ok_or(())?,
            "*" => x.checked_mul(y).ok_or(())?,
            "//" => floor_div(x, y)?,
            "%" => x.checked_sub(floor_div(x, y)?.checked_mul(y).ok_or(())?).ok_or(())?,
            "&" => x & y,
            "|" => x | y,
            "^" => x ^ y,
            "<<" if x == 0 && y >= 0 => 0,
            "<<" if (0..127).contains(&y) => x.checked_mul(1i128 << y).ok_or(())?,
            ">>" if y >= 0 => x >> y.min(127),
            "/" => {
                if y == 0 {
                    return Err(());
                }
                return Ok(V::Float(x as f64 / y as f64));
            }
            "**" if y >= 0 => x.checked_pow(u32::try_from(y).map_err(|_| ())?).ok_or(())?,
            "**" => return Ok(V::Float((x as f64).powf(y as f64))),
            _ => return Err(()),
        }));
    }
    let (x, y) = (f(&x), f(&y));
    Ok(V::Float(match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" if y != 0.0 => x / y,
        "//" if y != 0.0 => (x / y).floor(),
        "%" if y != 0.0 => {
            let r = x % y;
            if r != 0.0 && ((r < 0.0) != (y < 0.0)) {
                r + y
            } else {
                r
            }
        }
        "**" => x.powf(y),
        _ => return Err(()),
    }))
}

fn eval(e: &E) -> R<V> {
    match e {
        E::Lit(v) => Ok(v.clone()),
        E::Name => Err(()),
        E::Not(x) => Ok(V::Bool(!truthy(&eval(x)?))),
        E::And(a, b) => {
            let x = eval(a)?;
            if truthy(&x) {
                eval(b)
            } else {
                Ok(x)
            }
        }
        E::Or(a, b) => {
            let x = eval(a)?;
            if truthy(&x) {
                Ok(x)
            } else {
                eval(b)
            }
        }
        E::Cmp(first, rest) => {
            let mut left = eval(first)?;
            for (op, r) in rest {
                let right = eval(r)?;
                if !compare(op, &left, &right)? {
                    return Ok(V::Bool(false));
                }
                left = right;
            }
            Ok(V::Bool(true))
        }
        E::Bin(op, a, b) => {
            let (x, y) = (eval(a)?, eval(b)?);
            arith(op, &x, &y)
        }
        E::Un(op, a) => {
            let x = eval(a)?;
            match (*op, num(&x).ok_or(())?) {
                ("+", N::I(n)) => Ok(V::Int(n)),
                ("+", N::F(v)) => Ok(V::Float(v)),
                ("-", N::I(n)) => Ok(V::Int(n.checked_neg().ok_or(())?)),
                ("-", N::F(v)) => Ok(V::Float(-v)),
                ("~", N::I(n)) => Ok(V::Int(!n)),
                _ => Err(()),
            }
        }
    }
}

/// `bool(eval(src))`, or None when Python would raise an exception
pub fn truth(src: &str) -> Option<bool> {
    // eval() ignores leading spaces and tabs
    let t = tokens(src).ok()?;
    let mut p = P { t, i: 0 };
    let e = p.or().ok()?;
    if p.i != p.t.len() {
        return None;
    }
    eval(&e).ok().map(|v| truthy(&v))
}

#[cfg(test)]
mod tests {
    use super::truth;

    #[test]
    fn python_semantics() {
        let t = |s| truth(s);
        assert_eq!(t(" (5 == 5)"), Some(true));
        assert_eq!(t("(5 == 6)"), Some(false));
        assert_eq!(t("('0101_0011' == '0101_0011')"), Some(true));
        assert_eq!(t("((1 == 1) and (2 == 2) and ('a' == 'b'))"), Some(false));
        assert_eq!(t("(0x1 == 0x01)"), Some(true));
        assert_eq!(t("(0b101 == 5)"), Some(true));
        assert_eq!(t("(2.718282 > 2.7) and (2.718282 < 2.8)"), Some(true));
        assert_eq!(t("(3.000000 == 3)"), Some(true));
        assert_eq!(t("(x == 1)"), None);
        assert_eq!(t("(False and x)"), Some(false));
        assert_eq!(t("(True and x)"), None);
        assert_eq!(t("('Test' in 'xTesty')"), Some(true));
        assert_eq!(t("(1 in 'x')"), None);
        assert_eq!(t("('1' == 1)"), Some(false));
        assert_eq!(t("('1' < 1)"), None);
        assert_eq!(t("(007 == 7)"), None);
        assert_eq!(t("(00 == 0)"), Some(true));
        assert_eq!(t("( -5 == -5)"), Some(true));
        assert_eq!(t("(((1 << 4) + (2 << 2) + 3) == 27) "), Some(true));
        assert_eq!(t("(((3 << 64) + (2 << 32) + 1) == 55340232229718589441)"), Some(true));
        assert_eq!(t("(True)"), Some(true));
        assert_eq!(t("True"), Some(true));
        assert_eq!(t("(False)"), Some(false));
        assert_eq!(t("(1 == 1"), None);
        assert_eq!(t("('a' 'b' == 'ab')"), Some(true));
        assert_eq!(t("(1 < 2 < 3)"), Some(true));
        assert_eq!(t("(3 > 2 > 2)"), Some(false));
        assert_eq!(t("(-7 // 2 == -4) and (-7 % 2 == 1)"), Some(true));
        assert_eq!(t("(1/0)"), None);
        assert_eq!(t("(1x1 == 1)"), None);
        assert_eq!(t("(5 == 5) # comment"), Some(true));
        assert_eq!(t("('it\\'s' == \"it's\")"), Some(true));
        assert_eq!(t("(not 0)"), Some(true));
        assert_eq!(t("(len('a'))"), None);
    }
}
