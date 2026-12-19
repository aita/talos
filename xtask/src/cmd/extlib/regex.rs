//! A small backtracking regular-expression matcher for the runners'
//! `--filter` option, with Python `re.search` semantics for the common
//! syntax: literals, `.`, classes `[a-z_]` / `[^...]`, `\d \w \s \D \W \S
//! \b \B`, escapes, `^ $ \A \Z`, groups `(...)` `(?:...)`, alternation and
//! the quantifiers `* + ? {m} {m,} {m,n}` (greedy or lazy with `?`).

#[derive(Debug)]
enum Node {
    Char(char),
    Any,
    /// (ranges, negated)
    Class(Vec<Item>, bool),
    Start,
    End,
    /// \A, \Z
    TextStart,
    TextEnd,
    /// \b (true) or \B
    WordB(bool),
    Group(Vec<Vec<Node>>),
    Repeat(Box<Node>, usize, Option<usize>, bool),
}

#[derive(Debug, Clone, Copy)]
enum Item {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

impl Item {
    fn has(self, c: char) -> bool {
        match self {
            Item::Range(a, b) => a <= c && c <= b,
            Item::Digit(p) => c.is_numeric() == p,
            Item::Word(p) => is_word(c) == p,
            Item::Space(p) => super::text::is_space(c) == p,
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[derive(Debug)]
pub struct Regex {
    alts: Vec<Vec<Node>>,
}

struct Parser<'a> {
    c: &'a [char],
    i: usize,
}

impl Parser<'_> {
    fn err(&self, m: &str) -> String {
        format!("{m} at position {}", self.i)
    }

    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn alts(&mut self) -> Result<Vec<Vec<Node>>, String> {
        let mut alts = vec![self.seq()?];
        while self.peek() == Some('|') {
            self.i += 1;
            alts.push(self.seq()?);
        }
        Ok(alts)
    }

    fn seq(&mut self) -> Result<Vec<Node>, String> {
        let mut v = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            v.push(self.quant(atom)?);
        }
        Ok(v)
    }

    fn number(&mut self) -> Option<usize> {
        let st = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        self.c[st..self.i].iter().collect::<String>().parse().ok()
    }

    fn quant(&mut self, atom: Node) -> Result<Node, String> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                // {m}, {m,}, {,n}, {m,n}; anything else is a literal '{'
                let save = self.i;
                self.i += 1;
                let m = self.number();
                let r = if self.peek() == Some(',') {
                    self.i += 1;
                    let n = self.number();
                    (m.unwrap_or(0), n)
                } else {
                    match m {
                        Some(m) => (m, Some(m)),
                        None => {
                            self.i = save;
                            return Ok(atom);
                        }
                    }
                };
                if self.peek() != Some('}') {
                    self.i = save;
                    return Ok(atom);
                }
                r // the '}' is consumed below
            }
            _ => return Ok(atom),
        };
        self.i += 1;
        if matches!(atom, Node::Start | Node::End | Node::TextStart | Node::TextEnd | Node::WordB(_)) {
            return Err(self.err("nothing to repeat"));
        }
        if let Some(n) = max {
            if n < min {
                return Err(self.err("min repeat greater than max repeat"));
            }
        }
        let greedy = if self.peek() == Some('?') {
            self.i += 1;
            false
        } else {
            true
        };
        if matches!(self.peek(), Some('*' | '+' | '?')) {
            return Err(self.err("multiple repeat"));
        }
        Ok(Node::Repeat(Box::new(atom), min, max, greedy))
    }

    /// an escape after '\' (outside or inside a class)
    fn escape(&mut self, in_class: bool) -> Result<Result<char, Item>, String> {
        let Some(c) = self.peek() else {
            return Err(self.err("bad escape (end of pattern)"));
        };
        self.i += 1;
        Ok(match c {
            'd' => Err(Item::Digit(true)),
            'D' => Err(Item::Digit(false)),
            'w' => Err(Item::Word(true)),
            'W' => Err(Item::Word(false)),
            's' => Err(Item::Space(true)),
            'S' => Err(Item::Space(false)),
            'n' => Ok('\n'),
            't' => Ok('\t'),
            'r' => Ok('\r'),
            'f' => Ok('\x0c'),
            'v' => Ok('\x0b'),
            'a' => Ok('\x07'),
            'b' if in_class => Ok('\x08'),
            '0' => Ok('\0'),
            'x' => {
                let h: String = self.c.get(self.i..self.i + 2).unwrap_or(&[]).iter().collect();
                let v = u32::from_str_radix(&h, 16).map_err(|_| self.err("bad \\x escape"))?;
                self.i += 2;
                Ok(char::from_u32(v).unwrap())
            }
            c if c.is_ascii_alphanumeric() => return Err(self.err(&format!("bad escape \\{c}"))),
            c => Ok(c),
        })
    }

    fn atom(&mut self) -> Result<Node, String> {
        let c = self.peek().unwrap();
        self.i += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '*' | '+' | '?' => return Err(self.err("nothing to repeat")),
            '(' => {
                if self.peek() == Some('?') {
                    if self.c.get(self.i + 1) == Some(&':') {
                        self.i += 2;
                    } else {
                        return Err(self.err("unsupported group extension (?"));
                    }
                }
                let alts = self.alts()?;
                if self.peek() != Some(')') {
                    return Err(self.err("missing ), unterminated subpattern"));
                }
                self.i += 1;
                Node::Group(alts)
            }
            '[' => {
                let neg = self.peek() == Some('^');
                if neg {
                    self.i += 1;
                }
                let mut items = Vec::new();
                let mut first = true;
                loop {
                    let Some(c) = self.peek() else {
                        return Err(self.err("unterminated character set"));
                    };
                    self.i += 1;
                    if c == ']' && !first {
                        break;
                    }
                    first = false;
                    let lo = if c == '\\' {
                        match self.escape(true)? {
                            Ok(c) => c,
                            Err(it) => {
                                items.push(it);
                                continue;
                            }
                        }
                    } else {
                        c
                    };
                    if self.peek() == Some('-') && self.c.get(self.i + 1).is_some_and(|&n| n != ']') {
                        self.i += 1;
                        let h = self.peek().unwrap();
                        self.i += 1;
                        let hi = if h == '\\' {
                            match self.escape(true)? {
                                Ok(c) => c,
                                Err(_) => return Err(self.err("bad character range")),
                            }
                        } else {
                            h
                        };
                        if hi < lo {
                            return Err(self.err("bad character range"));
                        }
                        items.push(Item::Range(lo, hi));
                    } else {
                        items.push(Item::Range(lo, lo));
                    }
                }
                Node::Class(items, neg)
            }
            '\\' => match self.peek() {
                Some('A') => {
                    self.i += 1;
                    Node::TextStart
                }
                Some('Z') => {
                    self.i += 1;
                    Node::TextEnd
                }
                Some('b') => {
                    self.i += 1;
                    Node::WordB(true)
                }
                Some('B') => {
                    self.i += 1;
                    Node::WordB(false)
                }
                _ => match self.escape(false)? {
                    Ok(c) => Node::Char(c),
                    Err(it) => Node::Class(vec![it], false),
                },
            },
            c => Node::Char(c),
        })
    }
}

impl Regex {
    pub fn new(pat: &str) -> Result<Regex, String> {
        let c: Vec<char> = pat.chars().collect();
        let mut p = Parser { c: &c, i: 0 };
        let alts = p.alts()?;
        if p.i != c.len() {
            return Err(p.err("unbalanced parenthesis"));
        }
        Ok(Regex { alts })
    }

    /// whether the pattern matches anywhere in `s` (re.search)
    pub fn is_match(&self, s: &str) -> bool {
        let s: Vec<char> = s.chars().collect();
        let m = Matcher { s: &s };
        (0..=s.len()).any(|i| m.alts(&self.alts, i, &mut |_| true))
    }
}

struct Matcher<'a> {
    s: &'a [char],
}

impl Matcher<'_> {
    fn alts(&self, alts: &[Vec<Node>], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
        alts.iter().any(|a| self.seq(a, i, k))
    }

    /// does a single-position node match at i
    fn one(&self, n: &Node, i: usize) -> Option<usize> {
        let c = *self.s.get(i)?;
        let ok = match n {
            Node::Char(x) => *x == c,
            Node::Any => c != '\n',
            Node::Class(items, neg) => items.iter().any(|it| it.has(c)) != *neg,
            _ => unreachable!(),
        };
        ok.then_some(i + 1)
    }

    fn seq(&self, nodes: &[Node], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
        let Some((n, rest)) = nodes.split_first() else {
            return k(i);
        };
        let s = self.s;
        match n {
            Node::Char(_) | Node::Any | Node::Class(..) => match self.one(n, i) {
                Some(j) => self.seq(rest, j, k),
                None => false,
            },
            Node::Start | Node::TextStart => i == 0 && self.seq(rest, i, k),
            Node::End => (i == s.len() || (i + 1 == s.len() && s[i] == '\n')) && self.seq(rest, i, k),
            Node::TextEnd => i == s.len() && self.seq(rest, i, k),
            Node::WordB(want) => {
                let a = i > 0 && is_word(s[i - 1]);
                let b = i < s.len() && is_word(s[i]);
                (a != b) == *want && self.seq(rest, i, k)
            }
            Node::Group(alts) => self.alts(alts, i, &mut |j| self.seq(rest, j, k)),
            Node::Repeat(body, min, max, greedy) => self.rep(body, *min, *max, *greedy, 0, i, rest, k),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rep(
        &self,
        body: &Node,
        min: usize,
        max: Option<usize>,
        greedy: bool,
        count: usize,
        i: usize,
        rest: &[Node],
        k: &mut dyn FnMut(usize) -> bool,
    ) -> bool {
        let can_stop = count >= min;
        let can_more = max.is_none_or(|m| count < m);
        if !greedy && can_stop && self.seq(rest, i, k) {
            return true;
        }
        if can_more {
            let more = self.seq(std::slice::from_ref(body), i, &mut |j| {
                // an empty iteration cannot make progress
                if j == i && count >= min {
                    return false;
                }
                self.rep(body, min, max, greedy, count + 1, j, rest, k)
            });
            if more {
                return true;
            }
        }
        greedy && can_stop && self.seq(rest, i, k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, s: &str) -> bool {
        Regex::new(p).unwrap().is_match(s)
    }

    #[test]
    fn search() {
        assert!(m("chapter-18", "chapter-18/18.5--x.sv"));
        assert!(!m("^18", "chapter-18/x"));
        assert!(m("^chapter-(5|6)/", "chapter-6/a.sv"));
        assert!(m("a.*b$", "xxa--b"));
        assert!(!m("a.*b$", "xxa--bc"));
        assert!(m(r"\d{2,3}\.", "ab123.x"));
        assert!(!m(r"^\d{4}$", "123"));
        assert!(m("[^a-c]x", "dx"));
        assert!(!m("^[a-c]+$", "abcd"));
        assert!(m("(?:ab)+c", "xababc"));
        assert!(m("br_gh\\d+|sdf", "x_sdf_y"));
        assert!(m(r"\bfoo\b", "a foo b"));
        assert!(!m(r"\bfoo\b", "afoob"));
        assert!(m("a{,2}b", "b"));
        assert!(m("x{a", "x{a"));
        assert!(m("(a*)*b", "aaab"));
        assert!(!m("(a*)*b", "aaaa"));
        assert!(m("a+?b", "aab"));
        assert!(Regex::new("(ab").is_err());
        assert!(Regex::new("*a").is_err());
        assert!(Regex::new("[a").is_err());
    }
}
