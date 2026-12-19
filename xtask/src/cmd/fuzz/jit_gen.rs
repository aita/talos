//! The typed design generator of `cargo xtask fuzz-jit` (the other half of
//! the seeds use the generator in jit.rs). Designs mix 4-state and 2-state
//! types (logic, reg, bit, int, byte, shortint, longint, integer), signed
//! and unsigned vectors of 1 to 130 bits, unpacked memories and functions,
//! and read and write them through every kind of select, so that the
//! operators of compiled code meet signed, mixed-signedness, x/z and
//! out-of-range operands. Processes: clock domains (posedge and negedge of
//! the clock, an asynchronous reset, a clock derived from a register bit)
//! with several and overlapping nonblocking assignments, and combinational
//! logic (assign, always_comb, always @*) that the JIT settles after each
//! edge. Processes counting how often they run check the scheduling.
//!
//! Race freedom (both engines must give the same output, so the design must
//! not depend on the order of processes in a time step):
//!   - every clocked variable and memory is written by one clocked process
//!     only, with nonblocking assignments (blocking temporaries are local
//!     to their process);
//!   - combinational variables are written by one process each and read
//!     only variables of clock domains, inputs and earlier combinational
//!     variables (no loops); they never read what they write (the
//!     interpreter re-runs an always @* that does);
//!   - inputs change only between clock edges (from the testbench);
//!   - the domain of a derived clock (a register bit) reads neither
//!     combinational variables nor variables of its own domain's clock
//!     source's readers: combinational values change in the time step of
//!     the derived edge.

use super::rng::Rng;

#[derive(Clone, Debug)]
struct V {
    name: String,
    w: u32,
    signed: bool,
    /// declared without a range (no selects)
    scalar: bool,
}

#[derive(Clone, Debug)]
struct Mem {
    name: String,
    w: u32,
    /// unpacked bounds [lo:hi]
    lo: i64,
    hi: i64,
}

#[derive(Clone, Debug)]
struct Func {
    name: String,
    /// widths of the arguments
    args: Vec<u32>,
    /// width of the result
    ret: u32,
}

const WIDTHS: [u32; 29] = [
    1, 1, 1, 2, 3, 4, 4, 5, 7, 8, 8, 8, 12, 13, 16, 16, 17, 31, 32, 32, 33, 48, 63, 64, 64, 65,
    96, 127, 128,
];

pub struct Gen {
    rng: Rng,
    /// variables expressions may read
    rd: Vec<V>,
    /// memories expressions may read
    mrd: Vec<Mem>,
    funcs: Vec<Func>,
    /// a loop variable expressions may read (in a for loop)
    lv: Option<String>,
    items: Vec<String>,
    nfor: u32,
}

impl Gen {
    pub fn new(rng: Rng) -> Gen {
        Gen {
            rng,
            rd: Vec::new(),
            mrd: Vec::new(),
            funcs: Vec::new(),
            lv: None,
            items: Vec::new(),
            nfor: 0,
        }
    }

    // ------------------------------------------------------------ types

    /// a declaration of `name`: (the declaration, the variable)
    fn decl_var(&mut self, name: &str, net: bool) -> (String, V) {
        let k = self.rng.random();
        if !net && k < 0.25 {
            let (t, w, s) = self.rng.choice(&[
                ("int", 32, true),
                ("integer", 32, true),
                ("byte", 8, true),
                ("shortint", 16, true),
                ("longint", 64, true),
                ("int unsigned", 32, false),
                ("byte unsigned", 8, false),
            ]);
            return (format!("{t} {name};"), V { name: name.into(), w, signed: s, scalar: false });
        }
        // (rarely wider than 128 bits: the JIT compiles no wider values)
        let w = if self.rng.random() < 0.03 { 130 } else { self.rng.choice(&WIDTHS) };
        let signed = self.rng.random() < 0.45;
        let kw = if net {
            "wire"
        } else if self.rng.random() < 0.25 {
            "bit"
        } else {
            self.rng.choice(&["logic", "logic", "reg"])
        };
        let sg = if signed { " signed" } else { "" };
        let scalar = w == 1 && self.rng.random() < 0.5;
        let rg = if scalar { String::new() } else { format!(" [{}:0]", w - 1) };
        (format!("{kw}{sg}{rg} {name};"), V { name: name.into(), w, signed, scalar })
    }

    // ------------------------------------------------------------ expressions

    /// a constant of `w` bits (or unsized)
    fn konst(&mut self, w: u32) -> String {
        self.konst_w(w).0
    }

    /// a constant and its width
    fn konst_w(&mut self, w: u32) -> (String, u32) {
        let r = &mut self.rng;
        let s = if r.random() < 0.3 { "s" } else { "" };
        let c = match r.index(12) {
            0..=2 => {
                let n = w.min(16);
                // (mostly known: x/z operands make most results x)
                let set = if r.random() < 0.3 { "0101xz" } else { "01" };
                let b: String = (0..n).map(|_| r.char_of(set)).collect();
                format!("{w}'{s}b{b}")
            }
            3 => format!("{w}'{s}h{:x}", r.bits(w.min(128))),
            4 => return (r.choice(&["0", "1", "2", "-1", "3", "7", "-8", "100"]).into(), 32),
            5 => format!("-{w}'{s}d{}", r.below(1000)),
            6 | 7 => {
                // edge values: all ones, the sign bit, maximum positive
                let w2 = w.min(128);
                let v = match r.index(4) {
                    0 => super::rng::mask(w2),
                    1 => 1u128 << (w2 - 1),
                    2 if w2 > 1 => (1u128 << (w2 - 1)) - 1,
                    _ => 0,
                };
                format!("{w}'{s}h{v:x}")
            }
            8 if r.random() < 0.05 => return (r.choice(&["'0", "'x", "'z"]).into(), 1),
            8 if r.random() < 0.5 => return (r.choice(&["1'bx", "1'bz", "4'bx", "8'bz"]).into(), 8),
            _ => format!("{w}'{s}h{:x}", r.bits(w.min(64))),
        };
        (c, w)
    }

    /// a value for an input: often a small or edge value, so that operands
    /// are often equal (a < b and a <= b differ only there) or of
    /// opposite signs
    fn stim_val(&mut self, w: u32) -> String {
        let w2 = w.min(128);
        match self.rng.index(10) {
            0..=3 => format!("{w}'d{}", self.rng.below(4.min(1 << w.min(8)))),
            4 => "'1".into(),
            5 => format!("{w}'h{:x}", super::rng::mask(w2) - 1),
            6 => format!("{w}'h{:x}", 1u128 << (w2 - 1)),
            _ => self.konst(w),
        }
    }

    fn var(&mut self) -> V {
        self.rng.choice(&self.rd)
    }

    /// an index of a w-bit vector: in range, in range of a variable's
    /// value, or anything (indices of at most 64 bits: the JIT compiles no
    /// wider ones)
    fn index(&mut self, w: u32, d: u32) -> String {
        let k = self.rng.random();
        if k < 0.3 {
            return self.rng.randint(0, w as i64 - 1).to_string();
        }
        if let (true, Some(l)) = (k < 0.4, self.lv.clone()) {
            return l;
        }
        if k < 0.75 {
            let v = self.var();
            let m = (w.next_power_of_two() - 1).max(1);
            return match self.rng.index(3) {
                0 if v.w <= 64 => format!("({} & {m})", v.name),
                1 if !v.scalar => format!("{}[{}:0]", v.name, m.count_ones().min(v.w) - 1),
                _ if v.w <= 64 => format!("({} % {w})", v.name),
                _ => format!("{}[{}:0]", v.name, m.count_ones().min(v.w) - 1),
            };
        }
        if k < 0.85 {
            return self.rng.choice(&["-1", "1'bx", "(4'b1z00)"]).to_string();
        }
        self.expr_max(d + 2, 64)
    }

    fn select(&mut self, d: u32) -> (String, u32) {
        let v = self.var();
        let w = v.w;
        let n = &v.name;
        if v.scalar || w == 1 && self.rng.random() < 0.7 {
            return (n.clone(), w);
        }
        match self.rng.index(4) {
            0 => (format!("{n}[{}]", self.index(w, d)), 1),
            1 => {
                let (a, b) = (self.rng.below(w as u64), self.rng.below(w as u64));
                (format!("{n}[{}:{}]", a.max(b), a.min(b)), (a.max(b) - a.min(b) + 1) as u32)
            }
            _ => {
                let k = self.rng.randint(1, (w as i64).min(70));
                let op = self.rng.choice(&["+:", "-:"]);
                (format!("{n}[{} {op} {k}]", self.index(w, d)), k as u32)
            }
        }
    }

    fn primary(&mut self, d: u32) -> (String, u32) {
        let k = self.rng.random();
        if k < 0.42 {
            let v = self.var();
            return (v.name, v.w);
        }
        if k < 0.6 {
            let w = self.rng.choice(&WIDTHS);
            return self.konst_w(w);
        }
        if k < 0.84 {
            return self.select(d);
        }
        if k < 0.94 && !self.mrd.is_empty() {
            let m = self.rng.choice(&self.mrd);
            let i = self.mem_index(&m, d);
            if self.rng.random() < 0.3 && m.w > 1 {
                return (format!("{}[{i}][{}]", m.name, self.index(m.w, d)), 1);
            }
            return (format!("{}[{i}]", m.name), m.w);
        }
        if !self.funcs.is_empty() && d < 3 {
            let f = self.rng.choice(&self.funcs);
            let a: Vec<String> = f.args.iter().map(|_| self.expr(d + 2)).collect();
            return (format!("{}({})", f.name, a.join(", ")), f.ret);
        }
        let v = self.var();
        (v.name, v.w)
    }

    fn mem_index(&mut self, m: &Mem, d: u32) -> String {
        let k = self.rng.random();
        if k < 0.25 {
            return self.rng.randint(m.lo, m.hi).to_string();
        }
        if k < 0.85 {
            let v = self.var();
            if v.w > 64 {
                return format!("{}[2:0]", v.name);
            }
            let n = (m.hi - m.lo + 1) as u64;
            return match self.rng.index(3) {
                0 => format!("({} & {})", v.name, n.next_power_of_two() - 1 + m.lo as u64),
                1 => format!("({} % {n} + {})", v.name, m.lo),
                _ => v.name,
            };
        }
        self.index(8, d)
    }

    /// an expression of at most `max` bits (self-determined)
    fn expr_max(&mut self, d: u32, max: u32) -> String {
        self.ex_max(d, max).0
    }

    fn ex_max(&mut self, d: u32, max: u32) -> (String, u32) {
        for _ in 0..20 {
            let (e, w) = self.ex(d);
            if w <= max {
                return (e, w);
            }
        }
        let v = self.var();
        if v.w <= max {
            (v.name, v.w)
        } else if v.scalar {
            (format!("{}[0]", v.name), 1)
        } else {
            (format!("{}[{}:0]", v.name, max - 1), max)
        }
    }

    /// an expression; the JIT compiles expressions of at most 128 bits
    pub fn expr(&mut self, d: u32) -> String {
        if self.rng.random() < 0.03 {
            return self.ex(d).0;
        }
        // (one operator on variables: a wrong result of a deep expression is
        // often masked by the operators above it)
        if d == 0 && self.rng.random() < 0.45 {
            return self.simple();
        }
        self.expr_max(d, 128)
    }

    /// a variable, mostly, or a select or a constant
    fn leaf(&mut self) -> (String, u32) {
        let k = self.rng.random();
        if k < 0.7 {
            let v = self.var();
            (v.name, v.w)
        } else if k < 0.85 {
            self.select(2)
        } else {
            let w = self.rng.choice(&WIDTHS);
            self.konst_w(w)
        }
    }

    /// one operator on leaves, often signed
    fn simple(&mut self) -> String {
        let ((a, aw), (b, bw)) = (self.leaf(), self.leaf());
        let op = self.rng.choice(&[
            "+", "-", "*", "/", "%", "&", "|", "^", "~^", "==", "!=", "===", "!==", "==?", "!=?",
            "<", "<=", ">", ">=", "&&", "||", "<<", ">>", "<<<", ">>>", "**", "<", "<=", ">", ">=",
            ">>>", "/", "%",
        ]);
        // (division and power of at most 64 bits: the JIT compiles no wider)
        if matches!(op, "/" | "%" | "**") && aw.max(bw) > 64 {
            return format!("({a} & {b})");
        }
        let (a, b) = match self.rng.index(5) {
            0 | 1 => (format!("$signed({a})"), format!("$signed({b})")),
            2 => (format!("$unsigned({a})"), b),
            _ => (a, b),
        };
        if op == "**" {
            return format!("({a} ** {})", self.rng.choice(&["0", "1", "2", "3", "-1", "2'sb11", "-2"]));
        }
        format!("({a} {op} {b})")
    }

    /// an expression and its self-determined width
    fn ex(&mut self, d: u32) -> (String, u32) {
        if d > 2 || self.rng.random() < 0.25 + 0.2 * d as f64 {
            return self.primary(d);
        }
        let d1 = d + 1;
        match self.rng.index(24) {
            0..=8 => {
                let op = self.rng.choice(&[
                    "+", "-", "*", "/", "%", "&", "|", "^", "~^", "==", "!=", "===", "!==", "==?",
                    "!=?", "<", "<=", ">", ">=", "&&", "||", "<<", ">>", "<<<", ">>>", "&", "|",
                    "<", ">", ">>>", "/", "%", "<", "<=", "->", "<->",
                ]);
                // (division of at most 64 bits: the JIT compiles no wider)
                let div = matches!(op, "/" | "%");
                let (a, aw) = if div { self.ex_max(d1, 64) } else { self.ex(d1) };
                let shift = matches!(op, "<<" | ">>" | "<<<" | ">>>");
                let (b, bw) = if shift && self.rng.random() < 0.6 {
                    let b = self.rng.choice(&[
                        "1", "3", "7", "31", "32", "63", "64", "65", "127", "200", "3'd5", "-1",
                    ]);
                    (b.to_string(), 1)
                } else if shift {
                    (self.expr_max(d1, 64), 1)
                } else if div {
                    self.ex_max(d1, 64)
                } else {
                    self.ex(d1)
                };
                let w = match op {
                    "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "~^" => aw.max(bw),
                    _ if shift => aw,
                    _ => 1,
                };
                (format!("({a} {op} {b})"), w)
            }
            9 => {
                // a signed operation on signed operands: both sides
                let op = self.rng.choice(&["<", "<=", ">", ">=", "/", "%", ">>>", "*", "+", "-"]);
                let m = if matches!(op, "/" | "%") { 64 } else { 128 };
                let ((a, aw), (b, bw)) = (self.ex_max(d1, m), self.ex_max(d1, m));
                let w = if matches!(op, "<" | "<=" | ">" | ">=") {
                    1
                } else if op == ">>>" {
                    aw
                } else {
                    aw.max(bw)
                };
                (format!("($signed({a}) {op} $signed({b}))"), w)
            }
            10 => {
                let op = self.rng.choice(&["-", "~", "!", "&", "|", "^", "~&", "~|", "~^", "+"]);
                let (a, aw) = self.ex(d1);
                let w = if matches!(op, "-" | "~" | "+") { aw } else { 1 };
                (format!("({op}{a})"), w)
            }
            11 | 12 => {
                let c = self.expr_max(d1, 64);
                let ((a, aw), (b, bw)) = (self.ex(d1), self.ex(d1));
                (format!("({c} ? {a} : {b})"), aw.max(bw))
            }
            13 => {
                let n = self.rng.randint(2, 3);
                let xs: Vec<(String, u32)> = (0..n).map(|_| self.ex(d1)).collect();
                let w = xs.iter().map(|x| x.1).sum();
                let xs: Vec<String> = xs.into_iter().map(|x| x.0).collect();
                (format!("{{{}}}", xs.join(", ")), w)
            }
            14 => {
                let n = self.rng.randint(1, 5);
                let (a, aw) = self.ex(d1);
                (format!("{{{n}{{{a}}}}}"), aw * n as u32)
            }
            15 => {
                let (a, aw) = self.ex(d1);
                (format!("$signed({a})"), aw)
            }
            16 => {
                let (a, aw) = self.ex(d1);
                (format!("$unsigned({a})"), aw)
            }
            17 => {
                let w = self.rng.choice(&WIDTHS);
                let c = self.rng.choice(&["signed'", "unsigned'", ""]);
                let (a, aw) = self.ex(d1);
                if c.is_empty() {
                    (format!("{w}'({a})"), w)
                } else {
                    (format!("{c}({a})"), aw)
                }
            }
            18 => {
                let a = self.expr_max(d1, 64);
                let n = self.rng.randint(1, 3);
                let items: Vec<String> = (0..n)
                    .map(|_| {
                        if self.rng.random() < 0.5 {
                            let (x, y) = (self.expr_max(d + 2, 64), self.expr_max(d + 2, 64));
                            format!("[{x}:{y}]")
                        } else {
                            self.expr_max(d + 2, 64)
                        }
                    })
                    .collect();
                (format!("({a} inside {{{}}})", items.join(", ")), 1)
            }
            19 => {
                let (a, aw) = self.ex_max(d1, 64);
                let e = self.rng.choice(&["0", "1", "2", "3", "2'b11", "-1", "4'sd7", "2'sb11"]);
                (format!("({a} ** {e})"), aw)
            }
            20 => {
                // comparisons of mixed signedness: unsigned unless both are
                // signed
                let op = self.rng.choice(&["<", "<=", ">", ">="]);
                let a = self.expr(d1);
                let kw = self.rng.choice(&WIDTHS);
                let b = self.konst(kw);
                (format!("({a} {op} {b})"), 1)
            }
            _ => {
                let op = self.rng.choice(&["+", "-", "&", "|", "^"]);
                let ((a, aw), (b, bw)) = (self.ex(d1), self.ex(d1));
                (format!("({a} {op} {b})"), aw.max(bw))
            }
        }
    }

    // ------------------------------------------------------------ statements

    /// a target of an assignment: the whole variable or a select of it
    fn lhs(&mut self, t: &V, d: u32) -> String {
        let n = &t.name;
        let w = t.w;
        if t.scalar || self.rng.random() < 0.55 {
            return n.clone();
        }
        match self.rng.index(4) {
            0 => format!("{n}[{}]", self.index(w, d + 1)),
            1 => {
                let (a, b) = (self.rng.below(w as u64), self.rng.below(w as u64));
                format!("{n}[{}:{}]", a.max(b), a.min(b))
            }
            _ => {
                let k = self.rng.randint(1, (w as i64).min(40));
                let op = self.rng.choice(&["+:", "-:"]);
                format!("{n}[{} {op} {k}]", self.index(w, d + 1))
            }
        }
    }

    /// a statement assigning `targets` with `op` (= or <=); `mems`: the
    /// memories it may write
    fn stmt(&mut self, d: u32, targets: &[V], mems: &[Mem], op: &str) -> String {
        let r = self.rng.random();
        if d > 1 || r < 0.5 {
            if !mems.is_empty() && self.rng.random() < 0.2 {
                let m = self.rng.choice(mems);
                let i = self.mem_index(&m, d);
                return format!("{}[{i}] {op} {};", m.name, self.expr(0));
            }
            if targets.len() > 1 && self.rng.random() < 0.1 {
                let k = self.rng.randint(2, targets.len().min(3) as i64) as usize;
                let ts = self.rng.sample(targets, k);
                let ls: Vec<String> = ts.iter().map(|t| self.lhs(t, d)).collect();
                return format!("{{{}}} {op} {};", ls.join(", "), self.expr(0));
            }
            let t = self.rng.choice(targets);
            let l = self.lhs(&t, d);
            return format!("{l} {op} {};", self.expr(0));
        }
        let d1 = d + 1;
        if r < 0.65 {
            let c = self.expr(1);
            let x = self.block(d1, targets, mems, op);
            if self.rng.random() < 0.3 {
                return format!("if ({c}) {x}");
            }
            let y = self.block(d1, targets, mems, op);
            return format!("if ({c}) {x} else {y}");
        }
        if r < 0.85 {
            let kw = self.rng.choice(&["case", "casez", "casex", "case", "casez", "casex", "case inside"]);
            // (selectors of at most 64 bits: the JIT compiles no wider)
            let sel = self.expr_max(1, 64);
            let w = self.rng.choice(&[1, 2, 3, 4, 8]);
            let mut items = Vec::new();
            for _ in 0..self.rng.randint(1, 4) {
                let n = self.rng.randint(1, 2);
                let pats: Vec<String> = (0..n)
                    .map(|_| {
                        if self.rng.random() < 0.25 {
                            self.expr_max(2, 64)
                        } else {
                            let set = if kw == "case" { "01xz" } else { "01xz?" };
                            let b: String = (0..w).map(|_| self.rng.char_of(set)).collect();
                            format!("{w}'b{b}")
                        }
                    })
                    .collect();
                let body = self.block(d1, targets, mems, op);
                items.push(format!("{}: {body}", pats.join(", ")));
            }
            if self.rng.random() < 0.7 {
                items.push(format!("default: {}", self.block(d1, targets, mems, op)));
            }
            let kw2 = if kw == "case inside" { "case" } else { kw };
            let inside = if kw == "case inside" { " inside" } else { "" };
            return format!("{kw2} ({sel}){inside} {} endcase", items.join(" "));
        }
        // a loop with a constant count; the body may read the loop variable
        let n = self.rng.randint(1, 6);
        self.nfor += 1;
        let i = format!("i{}", self.nfor);
        let old = self.lv.replace(i.clone());
        let body = self.block(d1, targets, mems, op);
        self.lv = old;
        let step = self.rng.choice(&["++", "+= 1", "+= 2"]);
        let step = if step == "++" { format!("{i}++") } else { format!("{i} {step}") };
        format!("for (int {i} = 0; {i} < {n}; {step}) {body}")
    }

    fn block(&mut self, d: u32, targets: &[V], mems: &[Mem], op: &str) -> String {
        let n = self.rng.randint(1, 2);
        let s: Vec<String> = (0..n).map(|_| self.stmt(d, targets, mems, op)).collect();
        if n == 1 && self.rng.random() < 0.5 {
            s[0].clone()
        } else {
            format!("begin {} end", s.join(" "))
        }
    }

    // ------------------------------------------------------------ design

    fn func(&mut self, i: usize) -> Func {
        let name = format!("f{i}");
        let na = self.rng.randint(1, 3) as usize;
        let mut args = Vec::new();
        let mut ps = Vec::new();
        let mut vs = Vec::new();
        for j in 0..na {
            let (d, v) = self.decl_var(&format!("a{j}"), false);
            ps.push(format!("input {}", d.trim_end_matches(';')));
            args.push(v.w);
            vs.push(v);
        }
        let (rd, rv) = self.decl_var("r", false);
        let ret = rd.trim_end_matches(" r;").to_string();
        let old = std::mem::replace(&mut self.rd, vs.clone());
        let oldm = std::mem::take(&mut self.mrd);
        let oldf = std::mem::take(&mut self.funcs);
        let mut body = vec![format!("    {rd}"), format!("    r = {};", self.expr(1))];
        for _ in 0..self.rng.randint(0, 2) {
            // (the body may read r once it is assigned)
            self.rd.push(rv.clone());
            let s = self.stmt(1, std::slice::from_ref(&rv), &[], "=");
            body.push(format!("    {s}"));
        }
        body.push("    return r;".into());
        self.rd = old;
        self.mrd = oldm;
        self.funcs = oldf;
        let ret = ret.replace("reg", "logic");
        self.items.push(format!(
            "  function automatic {ret} {name}({});\n{}\n  endfunction",
            ps.join(", "),
            body.join("\n")
        ));
        Func { name, args, ret: rv.w }
    }

    pub fn gen(&mut self) -> String {
        let mut decls: Vec<String> = vec!["logic clk = 0;".into(), "logic rst_n = 1;".into()];
        // inputs, written by the testbench between clock edges
        let ni = self.rng.randint(1, 4);
        let mut ins = Vec::new();
        for i in 0..ni {
            let (d, v) = self.decl_var(&format!("in{i}"), false);
            decls.push(d);
            ins.push(v);
        }
        // functions read only their arguments
        self.rd = ins.clone();
        for i in 0..self.rng.randint(0, 2) as usize {
            let f = self.func(i);
            self.funcs.push(f);
        }
        // clocked variables: each written by one process of one domain
        let nq = self.rng.randint(2, 7);
        let mut qs = Vec::new();
        for i in 0..nq {
            let (mut d, v) = self.decl_var(&format!("q{i}"), false);
            if self.rng.random() < 0.7 {
                let k = self.konst(v.w);
                d = format!("{} = {k};", d.trim_end_matches(';'));
            }
            decls.push(d);
            qs.push(v);
        }
        let nm = self.rng.randint(0, 2);
        let mut mems = Vec::new();
        for i in 0..nm {
            let w = self.rng.choice(&[1, 4, 8, 16, 33, 64, 64]);
            let lo = self.rng.choice(&[0, 0, 2]);
            let hi = lo + self.rng.choice(&[3, 7, 5]);
            let t = self.rng.choice(&["logic", "bit", "logic signed", "reg"]);
            let name = format!("m{i}");
            decls.push(format!("{t} [{}:0] {name} [{lo}:{hi}];", w - 1));
            mems.push(Mem { name, w, lo, hi });
        }
        // domains: 0 posedge clk, 1 negedge clk, 2 posedge clk or negedge
        // rst_n, 3 a clock derived from bit 0 of q0 (posedge)
        let nblk = self.rng.randint(1, 4) as usize;
        let mut owners: Vec<Vec<V>> = vec![Vec::new(); nblk];
        for q in &qs {
            let k = self.rng.index(nblk);
            owners[k].push(q.clone());
        }
        let mut mown: Vec<Vec<Mem>> = vec![Vec::new(); nblk];
        for m in &mems {
            let k = self.rng.index(nblk);
            mown[k].push(m.clone());
        }
        let mut doms: Vec<usize> = (0..nblk)
            .map(|_| self.rng.choice(&[0, 0, 0, 1, 2, 3]))
            .collect();
        // (q0 must belong to another domain than the one it clocks)
        for (k, o) in owners.iter().enumerate() {
            if doms[k] == 3 && o.iter().any(|v| v.name == "q0") {
                doms[k] = 0;
            }
        }
        // combinational variables
        let nc = self.rng.randint(1, 8);
        let mut combs: Vec<V> = Vec::new();
        // read by counting processes: changes that last a moment are not
        // reported for variables written more than once by their process
        let mut simple: Vec<V> = Vec::new();
        let mut comb_items = Vec::new();
        self.rd = ins.iter().chain(&qs).cloned().collect();
        self.mrd = mems.clone();
        for i in 0..nc {
            let k = self.rng.random();
            let name = format!("c{i}");
            // (counting processes read only combinational variables that
            // read no other ones: the interpreter evaluates a variable that
            // reads two others again after each of them changed, and how
            // often it changes depends on the order of the processes)
            let direct = self.rng.random() < 0.5;
            let rd = std::mem::replace(&mut self.rd, ins.iter().chain(&qs).cloned().collect());
            if !direct {
                self.rd = rd.clone();
            }
            if k < 0.3 {
                let (d, v) = self.decl_var(&name, true);
                let e = self.expr(0);
                if self.rng.random() < 0.5 {
                    decls.push(d);
                    comb_items.push(format!("  assign {name} = {e};"));
                } else {
                    decls.push(format!("{} = {e};", d.trim_end_matches(';')));
                }
                if direct {
                    simple.push(v.clone());
                }
                combs.push(v);
            } else {
                let (d, v) = self.decl_var(&name, false);
                decls.push(d);
                let first = self.expr(0);
                let mut body = vec![format!("{name} = {first};")];
                let mut once = true;
                for _ in 0..self.rng.randint(0, 2) {
                    body.push(self.stmt(1, std::slice::from_ref(&v), &[], "="));
                    once = false;
                }
                let b = body.join(" ");
                // (always @* with a for loop: the interpreter's sensitivity
                // includes the loop variable, and the process wakes itself
                // up forever)
                let kw = if b.contains("for (") || self.rng.random() < 0.5 {
                    "always_comb"
                } else {
                    "always @*"
                };
                comb_items.push(format!("  {kw} begin {b} end"));
                if once && direct {
                    simple.push(v.clone());
                }
                combs.push(v.clone());
            }
            self.rd = rd;
            self.rd.push(combs.last().unwrap().clone());
        }
        let mut blocks = Vec::new();
        for k in 0..nblk {
            let dom = doms[k];
            let own = owners[k].clone();
            let om = mown[k].clone();
            if own.is_empty() && om.is_empty() {
                continue;
            }
            self.rd = if dom == 3 {
                // (the derived clock changes in the NBA region of another
                // domain: read only inputs, the clock and this domain's
                // variables)
                let d3: Vec<&V> = (0..nblk).filter(|&j| doms[j] == 3).flat_map(|j| &owners[j]).collect();
                ins.iter().chain(&qs[..1]).chain(d3).cloned().collect()
            } else {
                ins.iter().chain(&qs).chain(&combs).cloned().collect()
            };
            self.mrd = if dom == 3 {
                (0..nblk).filter(|&j| doms[j] == 3).flat_map(|j| mown[j].clone()).collect()
            } else {
                mems.clone()
            };
            let mut body = Vec::new();
            // blocking temporaries of the process
            let nt = self.rng.randint(0, 2);
            let mut tdecl = Vec::new();
            for j in 0..nt {
                let (d, v) = self.decl_var(&format!("t{k}_{j}"), false);
                tdecl.push(d);
                let e = self.expr(0);
                body.push(format!("{} = {e};", v.name));
                if self.rng.random() < 0.4 {
                    body.push(self.stmt(1, std::slice::from_ref(&v), &[], "="));
                }
                self.rd.push(v);
            }
            for _ in 0..self.rng.randint(1, 5) {
                let tg: Vec<V> = if own.is_empty() { Vec::new() } else { own.clone() };
                if tg.is_empty() {
                    let m = self.rng.choice(&om);
                    let i = self.mem_index(&m, 0);
                    body.push(format!("{}[{i}] <= {};", m.name, self.expr(0)));
                } else {
                    body.push(self.stmt(0, &tg, &om, "<="));
                }
            }
            let kw = self.rng.choice(&["always_ff", "always"]);
            let (sens, reset) = match dom {
                0 => ("posedge clk", false),
                1 => ("negedge clk", false),
                2 => ("posedge clk or negedge rst_n", true),
                _ => ("posedge q0[0]", false),
            };
            let sens = if dom == 3 && qs[0].scalar { "posedge q0" } else { sens };
            let mut b = body.join(" ");
            if reset {
                let rs: Vec<String> = own
                    .iter()
                    .map(|q| format!("{} <= {};", q.name, self.konst(q.w)))
                    .collect();
                b = format!("if (!rst_n) begin {} end else begin {b} end", rs.join(" "));
            }
            let lbl = if tdecl.is_empty() {
                String::new()
            } else {
                format!(" : b{k} {}", tdecl.join(" "))
            };
            blocks.push(format!("  {kw} @({sens}) begin{lbl} {b} end"));
        }
        // a bank of single operators on the inputs (whose values are often
        // small, equal or at the edges, see stim_val): in a clock domain
        // or combinational
        let mut bank = Vec::new();
        if self.rng.random() < 0.7 {
            self.rd = ins.clone();
            let n = self.rng.randint(4, 12);
            let clocked = self.rng.random() < 0.5;
            let mut body = Vec::new();
            for i in 0..n {
                let (d, v) = self.decl_var(&format!("o{i}"), !clocked);
                decls.push(d);
                let a = self.var();
                let b = if self.rng.random() < 0.2 { a.clone() } else { self.var() };
                let (mut x, mut y) = (a.name.clone(), b.name.clone());
                if self.rng.random() < 0.3 && !a.scalar && a.w > 2 {
                    // (a narrower select: the operand gets extended)
                    x = format!("{}[{}:0]", a.name, self.rng.randint(1, a.w as i64 - 1));
                }
                match self.rng.index(4) {
                    0 | 1 => {
                        x = format!("$signed({x})");
                        y = format!("$signed({y})");
                    }
                    2 => x = format!("$unsigned({x})"),
                    _ => {}
                }
                // (the operators whose signed and unsigned versions differ
                // twice as often)
                let op = self.rng.choice(&[
                    "+", "-", "*", "/", "%", "&", "|", "^", "==", "!=", "===", "<", "<=", ">", ">=",
                    "<<", ">>", "<<<", ">>>", "/", "%", "<", "<=", ">", ">=", ">>>", "*",
                ]);
                let e = if matches!(op, "/" | "%") && a.w.max(b.w) > 64 {
                    format!("({x} - {y})")
                } else {
                    format!("({x} {op} {y})")
                };
                if clocked {
                    body.push(format!("{} <= {e};", v.name));
                } else {
                    self.items.push(format!("  assign {} = {e};", v.name));
                }
                bank.push(v);
            }
            if clocked {
                blocks.push(format!("  always_ff @(posedge clk) begin {} end", body.join(" ")));
            }
        }
        // processes counting how often they run
        let mut cnt = Vec::new();
        let pool: Vec<V> = ins.iter().chain(&qs).chain(&simple).cloned().collect();
        let mut cnt_items = Vec::new();
        for i in 0..self.rng.randint(0, 3) {
            let c = format!("n{i}");
            cnt.push(c.clone());
            let k = self.rng.randint(1, 2.min(pool.len()) as i64) as usize;
            let sg: Vec<String> = self.rng.sample(&pool, k).into_iter().map(|v| v.name).collect();
            cnt_items.push(format!("  int {c} = 0;"));
            cnt_items.push(match self.rng.index(3) {
                0 => format!("  always @({}) {c} = {c} + 1;", sg.join(" or ")),
                1 => format!("  always @({}) {c} += 2;", sg.join(", ")),
                _ => format!("  always @(posedge {}) {c}++;", sg[0]),
            });
        }
        let mut out = vec!["module top;".to_string()];
        out.extend(decls.iter().map(|d| format!("  {d}")));
        out.append(&mut self.items);
        out.extend(comb_items);
        out.extend(blocks);
        out.extend(cnt_items);
        out.push("  initial begin".into());
        let stim = |g: &mut Gen, out: &mut Vec<String>, p: f64| {
            for v in &ins {
                if g.rng.random() < p {
                    let k = g.stim_val(v.w);
                    out.push(format!("    {} = {k};", v.name));
                }
            }
        };
        // a clock cycle: the edges and the values after the posedge (a task:
        // the stimulus between cycles is unrolled, every cycle has its own
        // input values)
        let mut names: Vec<(String, bool)> = ins
            .iter()
            .chain(&qs)
            .chain(&combs)
            .chain(&bank)
            .map(|v| (v.name.clone(), v.signed))
            .collect();
        for m in &mems {
            for _ in 0..2 {
                let i = self.rng.randint(m.lo, m.hi);
                names.push((format!("{}[{i}]", m.name), false));
            }
        }
        let fmts: Vec<&str> = names
            .iter()
            .map(|(_, s)| {
                if *s && self.rng.random() < 0.5 {
                    "%0d"
                } else {
                    self.rng.choice(&["%b", "%b", "%h"])
                }
            })
            .collect();
        let ns: Vec<&str> = names.iter().map(|(n, _)| n.as_str()).collect();
        let mut tick = vec!["  task tick;".to_string(), "    #1 clk = 1;".into()];
        tick.push(format!("    #1 $display(\"{}\", {});", fmts.join(" "), ns.join(", ")));
        if !cnt.is_empty() {
            tick.push(format!("    $display(\"cnt{}\", {});", " %0d".repeat(cnt.len()), cnt.join(", ")));
        }
        tick.push("    clk = 0;".into());
        tick.push("    #1;".into());
        tick.push("  endtask".into());
        let at = out.len() - 1;
        out.splice(at..at, tick);
        stim(self, &mut out, 1.0);
        for _ in 0..self.rng.randint(10, 40) {
            out.push("    tick;".into());
            stim(self, &mut out, 0.6);
            if self.rng.random() < 0.15 {
                out.push(format!("    rst_n = {};", self.rng.choice(&["0", "1", "1"])));
            }
        }
        out.push("    $finish;".into());
        out.push("  end".into());
        out.push("endmodule".into());
        out.join("\n") + "\n"
    }
}
