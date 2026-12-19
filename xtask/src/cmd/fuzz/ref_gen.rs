//! The design generators of `cargo xtask fuzz-ref`: deterministic,
//! race-free designs whose output iverilog and Talos must agree on. The
//! restrictions that keep away from iverilog's deviations from IEEE
//! 1364/1800 are listed in reference.rs and commented where they apply.

use super::rng::{mask, Rng};

#[derive(Clone, Debug)]
struct Var {
    name: String,
    /// the bounds as declared: [msb:lsb] (msb < lsb for ascending ranges)
    msb: i64,
    lsb: i64,
    signed: bool,
}

impl Var {
    fn new(name: impl Into<String>, msb: i64, lsb: i64, signed: bool) -> Var {
        Var {
            name: name.into(),
            msb,
            lsb,
            signed,
        }
    }
    fn width(&self) -> i64 {
        (self.msb - self.lsb).abs() + 1
    }
    fn lo(&self) -> i64 {
        self.msb.min(self.lsb)
    }
    fn hi(&self) -> i64 {
        self.msb.max(self.lsb)
    }
}

#[derive(Clone, Debug)]
struct Mem {
    name: String,
    width: i64,
    lo: i64,
    hi: i64,
    signed: bool,
}

/// the functions a design declares, callable in expressions
#[derive(Clone, Copy, Debug)]
enum Func {
    Fr,
    Fib,
    Fs,
    Fl,
    Clog,
}

struct Gen {
    rng: Rng,
    two: bool,
    decls: Vec<String>,
    vars: Vec<Var>,
    reals: Vec<String>,
    mems: Vec<Mem>,
    funcs: Vec<Func>,
    tasks: Vec<&'static str>,
    /// module items before the processes
    pre: Vec<String>,
    /// $signed / $unsigned allowed
    casts: bool,
    /// generating an operand of an arithmetic operator (see lshift)
    arith: bool,
    /// generating a shift amount (see amount)
    shamt: bool,
    /// $rtoi allowed (the JIT does not compile it: gen_procs mostly avoids it)
    rtoi: bool,
    ntag: u32,
}

const CONST_WIDTHS: [i64; 18] = [1, 2, 3, 4, 5, 7, 8, 12, 16, 31, 32, 33, 40, 63, 64, 65, 70, 128];

impl Gen {
    fn new(rng: Rng, two: bool) -> Gen {
        Gen {
            rng,
            two,
            decls: Vec::new(),
            vars: Vec::new(),
            reals: Vec::new(),
            mems: Vec::new(),
            funcs: Vec::new(),
            tasks: Vec::new(),
            pre: Vec::new(),
            casts: true,
            arith: false,
            shamt: false,
            rtoi: true,
            ntag: 0,
        }
    }

    fn tag(&mut self) -> String {
        self.ntag += 1;
        format!("E{}", self.ntag)
    }

    // ------------------------------------------------------------ constants

    fn bits(&mut self, w: i64) -> String {
        let r = &mut self.rng;
        if self.two || r.random() < 0.7 {
            return (0..w).map(|_| r.char_of("01")).collect();
        }
        (0..w)
            .map(|_| {
                let set = if r.random() < 0.5 { "01xz" } else { "0011x" };
                r.char_of(set)
            })
            .collect()
    }

    /// a sized constant of `w` bits
    fn konst(&mut self, w: i64) -> String {
        self.konst_any(Some(w), true)
    }

    /// a constant: of width `w` (random if None), sized or maybe unsized
    fn konst_any(&mut self, w: Option<i64>, sized: bool) -> String {
        let w = match w {
            Some(w) => w,
            None => self.rng.choice(&CONST_WIDTHS),
        };
        let k = self.rng.random();
        let s = if self.rng.random() < 0.3 { "s" } else { "" };
        if !sized && k < 0.4 {
            // (unsized decimal literals below 2**31: iverilog widens larger
            // ones; unsized signed literals only in decimal: iverilog
            // sign-extends 'sh8 to -8)
            let v: u64 = match self.rng.index(17) {
                15 => (1 << 31) - 1,
                16 => self.rng.bits(31) as u64,
                i => [0, 1, 2, 3, 5, 7, 8, 15, 16, 31, 32, 63, 100, 255, 1000][i],
            };
            if self.rng.random() < 0.3 {
                return format!("(-({v}))");
            }
            if self.rng.random() < 0.2 {
                return format!("'{s}d{}", v % (1 << 26));
            }
            if self.rng.random() < 0.2 {
                return format!("'h{v:x}");
            }
            return format!("{v}");
        }
        if !sized && k < 0.45 && !self.two {
            return self.rng.choice(&["'bx", "'bz", "'hx", "'b1x", "'b0z"]).into();
        }
        if k < 0.75 {
            let mut b = self.bits(w);
            if self.rng.random() < 0.3 && w > 4 {
                // fewer digits than the size
                b.truncate(self.rng.randint(1, w) as usize);
            }
            return format!("{w}'{s}b{b}");
        }
        let wu = w as u32;
        let mut v = self.rng.bits(wu);
        if self.rng.random() < 0.2 {
            v = self
                .rng
                .choice(&[0, 1, mask(wu), 1u128 << (wu - 1), (1u128 << (wu - 1)) - 1]);
        }
        if self.rng.random() < 0.15 && !self.two && w >= 4 {
            let mut hx: Vec<char> = format!("{v:x}").chars().collect();
            let i = self.rng.index(hx.len());
            hx[i] = self.rng.char_of("xz");
            let hx: String = hx.into_iter().collect();
            return format!("{w}'{s}h{hx}");
        }
        if self.rng.random() < 0.5 {
            return format!("{w}'{s}h{v:x}");
        }
        if self.rng.random() < 0.5 {
            return format!("{w}'{s}o{v:o}");
        }
        format!("{w}'{s}d{v}")
    }

    /// a value for a variable of gen_procs: often small, all ones or the
    /// sign bit, so that operands are often equal or of opposite signs
    fn stim_val(&mut self, w: i64) -> String {
        let wu = w as u32;
        match self.rng.index(8) {
            0..=2 => format!("{w}'d{}", self.rng.below(4.min(1 << wu.min(8)))),
            3 => format!("{w}'h{:x}", mask(wu)),
            4 => format!("{w}'h{:x}", 1u128 << (wu - 1)),
            _ => self.konst(w),
        }
    }

    /// one operator on two variables (or a variable and a constant)
    fn simple(&mut self) -> String {
        let a = self.rng.choice(&self.vars).name;
        let b = if self.rng.random() < 0.8 {
            self.rng.choice(&self.vars).name
        } else {
            let w = self.rng.choice(&[4, 8, 16, 32, 33]);
            self.konst(w)
        };
        let mut ops = vec![
            "+", "-", "*", "&", "|", "^", "~^", "==", "!=", "===", "!==", "<", "<=", ">", ">=",
            "&&", "||", ">>>", "<", "<=", ">", ">=", "/", "%", "/", "%", "*",
        ];
        if self.two {
            ops.retain(|o| !matches!(*o, "/" | "%"));
        }
        let op = self.rng.choice(&ops);
        if op == ">>>" {
            return format!("({a} >>> {})", self.rng.randint(0, 9));
        }
        let (a, b) = match self.rng.index(4) {
            0 => (format!("$signed({a})"), format!("$signed({b})")),
            1 => (format!("$unsigned({a})"), b),
            _ => (a, b),
        };
        let (a, b) = if matches!(op, "/" | "%") { self.div_opnds(a, b) } else { (a, b) };
        format!("({a} {op} {b})")
    }

    fn real_const(&mut self) -> String {
        let fixed = [
            "0.0", "1.0", "-1.0", "0.5", "-0.5", "1.5", "2.5", "-2.5", "3.25", "-7.75", "1e3",
            "1.5e-3", "123456.789", "-0.001", "1e10", "2.0", "0.1", "9.999",
        ];
        match self.rng.index(fixed.len() + 2) {
            i if i < fixed.len() => fixed[i].into(),
            i if i == fixed.len() => format!("{:.4}", self.rng.uniform(-1000.0, 1000.0)),
            _ => format!("{:.2}", self.rng.uniform(-10.0, 10.0)),
        }
    }

    // ------------------------------------------------------------ declarations

    /// memories, functions and tasks
    fn declare_extras(&mut self) {
        for i in 0..self.rng.randint(0, 2) {
            let w = self.rng.choice(&[1, 4, 8, 12, 33, 70]);
            let lo = self.rng.choice(&[0, 0, 1, 3]);
            let hi = lo + self.rng.randint(1, 7);
            let sg = self.rng.random() < 0.3 && w > 1;
            let name = format!("m{i}");
            let rg = if self.rng.random() < 0.3 {
                format!("[{hi}:{lo}]")
            } else {
                format!("[{lo}:{hi}]")
            };
            self.decls.push(format!(
                "reg{} [{}:0] {name} {rg};",
                if sg { " signed" } else { "" },
                w - 1
            ));
            self.mems.push(Mem {
                name,
                width: w,
                lo,
                hi,
                signed: sg,
            });
        }
        let ops = ["+", "-", "^", "|", "&", "*"];
        if self.rng.random() < 0.6 {
            let w = self.rng.choice(&[4, 8, 13, 40, 64, 70]);
            let (o1, o2) = (self.rng.choice(&ops), self.rng.choice(&ops));
            let c = self.rng.randint(0, 9);
            let sh = self.rng.choice(&[">>", ">>>", "<<"]);
            self.pre.push(format!(
                "  function automatic [{w}:0] fr(input [{}:0] x, input integer n);
    if (n <= 0) fr = x;
    else fr = fr(x {o1} (x {sh} 1), n - 1) {o2} {c};
  endfunction",
                w - 1
            ));
            self.funcs.push(Func::Fr);
        }
        if self.rng.random() < 0.4 {
            self.pre.push(
                "  function automatic integer fib(input integer n);
    if (n < 2) fib = n;
    else fib = fib(n - 1) + fib(n - 2);
  endfunction"
                    .into(),
            );
            self.funcs.push(Func::Fib);
        }
        if self.rng.random() < 0.5 {
            let sh = if !self.two {
                self.rng.choice(&[">>>", ">>", "<<<", "+", "-", "*", "/"])
            } else {
                self.rng.choice(&[">>>", ">>", "<<<", "+", "-", "*"])
            };
            let aw = self.rng.choice(&[4, 8, 16, 33]);
            self.pre.push(format!(
                "  function signed [{0}:0] fs(input signed [{0}:0] a, input [3:0] b);
    fs = a {sh} b;
  endfunction",
                aw - 1
            ));
            self.funcs.push(Func::Fs);
        }
        if self.rng.random() < 0.4 {
            let aw = self.rng.choice(&[8, 16, 20]);
            let cond = if !self.two {
                self.rng.choice(&["a[i]", "a[i] === 1'b1", "a[i] !== 1'b0", "!a[i]"])
            } else {
                self.rng.choice(&["a[i]", "!a[i]"])
            };
            self.pre.push(format!(
                "  function [15:0] fl(input [{}:0] a);
    integer i;
    begin
      fl = 0;
      for (i = 0; i < {aw}; i = i + 1)
        if ({cond}) fl = fl + i;
    end
  endfunction",
                aw - 1
            ));
            self.funcs.push(Func::Fl);
        }
        if self.rng.random() < 0.4 {
            let k = self.rng.randint(1, 300);
            let k2 = self.rng.randint(0, 3);
            self.pre.push(format!(
                "  function integer clog2f(input integer v);
    integer t;
    begin
      clog2f = 0;
      for (t = v - 1; t > 0; t = t >> 1) clog2f = clog2f + 1;
    end
  endfunction
  localparam LP = clog2f({k}) + {k2};
  localparam [LP:0] LQ = {{(LP + 1){{1'b1}}}};"
            ));
            self.funcs.push(Func::Clog);
        }
        if self.rng.random() < 0.5 {
            let aw = self.rng.choice(&[3, 8, 12]);
            let op = self.rng.choice(&["+", "^", "*", "-"]);
            let c = self.rng.randint(0, 99);
            self.pre.push(format!(
                "  task automatic tk(input [{}:0] a, inout [7:0] c, output [{}:0] b);
    begin
      b = {{a, c}} {op} {c};
      c = c + 1;
    end
  endtask",
                aw - 1,
                aw + 7
            ));
            self.tasks.push("tk");
        }
    }

    fn call(&mut self, f: Func, d: u32) -> String {
        match f {
            Func::Fr => {
                let e = self.opnd(d + 1, false, Some(false));
                format!("fr({e}, {})", self.rng.randint(-1, 5))
            }
            Func::Fib => format!("fib({})", self.rng.randint(0, 12)),
            Func::Fs => {
                let a = self.opnd(d + 1, false, Some(false));
                format!("fs({a}, {})", self.opnd(d + 1, false, Some(false)))
            }
            Func::Fl => format!("fl({})", self.opnd(d + 1, false, Some(false))),
            Func::Clog => self.rng.choice(&["LP", "{LQ}", "(LQ ^ LP)"]).into(),
        }
    }

    fn declare(&mut self, nvars: i64, nreals: i64) {
        for i in 0..nvars {
            let kind = self.rng.random();
            let name = format!("v{i}");
            if kind < 0.12 {
                self.decls.push(format!("integer {name};"));
                self.vars.push(Var::new(name, 31, 0, true));
                continue;
            }
            if kind < 0.16 {
                self.decls.push(format!("time {name};"));
                self.vars.push(Var::new(name, 63, 0, false));
                continue;
            }
            let w = self.rng.choice(&[
                1, 2, 3, 4, 5, 7, 8, 9, 12, 16, 17, 31, 32, 33, 48, 63, 64, 65, 80, 100, 128,
            ]);
            let lsb = if self.rng.random() < 0.8 {
                self.rng.choice(&[0, 0, 0, 0, 1, 3, 4, 8])
            } else {
                -self.rng.randint(1, 4)
            };
            let asc = self.rng.random() < 0.15;
            // (no 1-bit signed vectors: iverilog's %d field width of x is
            // 1, not 2)
            let signed = self.rng.random() < 0.4 && w > 1;
            let msb = lsb + w - 1;
            let rg = if asc {
                format!("[{lsb}:{msb}]")
            } else {
                format!("[{msb}:{lsb}]")
            };
            let sg = if signed { " signed" } else { "" };
            self.decls.push(format!("reg{sg} {rg} {name};"));
            self.vars.push(if asc {
                Var::new(name, lsb, msb, signed)
            } else {
                Var::new(name, msb, lsb, signed)
            });
        }
        for i in 0..nreals {
            self.decls.push(format!("real r{i};"));
            self.reals.push(format!("r{i}"));
        }
    }

    /// variables a real expression may read: iverilog converts signed
    /// values with x or z bits to real wrongly, and integers of more than
    /// 53 bits inexactly
    fn uvars(&self) -> Vec<Var> {
        let u: Vec<Var> = self
            .vars
            .iter()
            .filter(|v| (!v.signed || self.two) && v.width() <= 53)
            .cloned()
            .collect();
        if u.is_empty() {
            vec![Var::new("1'b1", 0, 0, false)]
        } else {
            u
        }
    }

    // ------------------------------------------------------------ expressions

    /// an index into v: in range, at the edges, out of range, or x
    fn index_expr(&mut self, v: &Var) -> String {
        let (lo, hi) = (v.lo(), v.hi());
        let k = self.rng.random();
        if k < 0.6 {
            return self.rng.randint(lo, hi).to_string();
        }
        if k < 0.75 && !self.two {
            return self.rng.choice(&[lo - 1, hi + 1, hi + 5, lo - 3]).to_string();
        }
        if k < 0.9 {
            let u = self.rng.choice(&self.vars);
            if self.two {
                // keep it in range: (u & 7) + lo is still unsigned-safe
                return if hi - lo >= 7 && lo >= 0 {
                    format!("(({} & 7) + {lo})", u.name)
                } else {
                    self.rng.randint(lo, hi).to_string()
                };
            }
            if u.width() <= 8 {
                return u.name;
            }
            // a 4-bit slice: iverilog drops the high bits of an index wider
            // than 32 bits instead of giving x
            let b = u.lo();
            return if u.msb > u.lsb {
                format!("{}[{}:{b}]", u.name, b + 3)
            } else {
                format!("{}[{b}:{}]", u.name, b + 3)
            };
        }
        if self.two {
            return self.rng.randint(lo, hi).to_string();
        }
        self.rng.choice(&["1'bx", "4'bz", "'bx"]).into()
    }

    fn mem_index(&mut self, m: &Mem) -> String {
        let k = self.rng.random();
        if self.two || k < 0.7 {
            // (constant indices in range: iverilog folds a constant
            // out-of-range m[9] to an unsized 'bx that fills the context)
            return self.rng.randint(m.lo, m.hi).to_string();
        }
        // (variable indices of at most 32 bits: iverilog drops the high
        // bits of wider ones; memories have no negative bound: iverilog
        // wraps m[14] of m[-2:3] to m[-2]); signed indices only of memories
        // from 0: iverilog subtracts the low bound in the width of a signed
        // index, so a 4-bit -8 reads m[8] of m[3:8])
        let c: Vec<&Var> = self
            .vars
            .iter()
            .filter(|v| v.width() <= 32 && (!v.signed || m.lo == 0))
            .collect();
        if c.is_empty() {
            return self.rng.randint(m.lo, m.hi).to_string();
        }
        c[self.rng.index(c.len())].name.clone()
    }

    fn primary(&mut self, d: u32, sized: bool) -> String {
        let k = self.rng.random();
        if !self.mems.is_empty() && k < 0.1 {
            let m = self.rng.choice(&self.mems);
            // (no part-selects of signed memory words: iverilog keeps them
            // signed)
            if self.rng.random() < 0.3 && m.width > 2 && !m.signed {
                let b = self.rng.randint(0, m.width - 2);
                let i = self.mem_index(&m);
                return format!("{}[{i}][{}:{b}]", m.name, b + 1);
            }
            return format!("{}[{}]", m.name, self.mem_index(&m));
        }
        if !self.funcs.is_empty() && k < 0.16 {
            let f = self.rng.choice(&self.funcs);
            return self.call(f, d);
        }
        let k = self.rng.random();
        if k < 0.45 {
            return self.rng.choice(&self.vars).name;
        }
        if k < 0.7 {
            return self.konst_any(None, sized);
        }
        let v = self.rng.choice(&self.vars);
        let w = v.width();
        let k2 = self.rng.random();
        if k2 < 0.35 {
            return format!("{}[{}]", v.name, self.index_expr(&v));
        }
        let (lo, hi) = (v.lo(), v.hi());
        if k2 < 0.65 && w > 1 {
            let (x, y) = (self.rng.randint(lo, hi), self.rng.randint(lo, hi));
            let (mut a, mut b) = (x.min(y), x.max(y));
            if !self.two && self.rng.random() < 0.1 {
                b = hi + self.rng.randint(1, 3);
            }
            if self.shamt && v.signed && (a, b) == (lo, hi) {
                // (see amount)
                a += 1;
            }
            return if v.msb >= v.lsb {
                format!("{}[{b}:{a}]", v.name)
            } else {
                format!("{}[{a}:{b}]", v.name)
            };
        }
        // (no out-of-range +:/-: selects of 1-bit vectors: the direction
        // of [n:n] is not defined; iverilog itself is not consistent)
        if w == 1 {
            return v.name;
        }
        let mut kw = self.rng.randint(1, (w + 2).min(12));
        // (no -: selects of ascending vectors: iverilog reads v[8 -: 3] of
        // v[8:10] as 000, not v[6:8] = xx0)
        let op = if v.msb >= v.lsb {
            self.rng.choice(&["+:", "-:"])
        } else {
            "+:"
        };
        if self.two {
            kw = self.rng.randint(1, w);
            let mut base = self.rng.randint(lo, hi - kw + 1);
            if op == "-:" {
                base += kw - 1;
            }
            return format!("{}[{base} {op} {kw}]", v.name);
        }
        let i = self.index_expr(&v);
        // (no -: selects with a constant base as wide as the vector or
        // wider: iverilog reads some partly out-of-range ones as the whole
        // vector, x3[4 -: 3] of reg [2:0] x3 as x3, not {xx, x3[2]})
        if op == "-:" && kw >= w && i.parse::<i64>().is_ok() {
            kw = w - 1;
        }
        format!("{}[{i} {op} {kw}]", v.name)
    }

    /// `f` with `self.arith` set to `a` (None: unchanged)
    fn with_arith(&mut self, a: Option<bool>, f: impl FnOnce(&mut Self) -> String) -> String {
        let old = self.arith;
        if let Some(a) = a {
            self.arith = a;
        }
        let s = f(self);
        self.arith = old;
        s
    }

    /// an operand of an operator: arithmetic (Some(true)), self-determined
    /// or of a comparison (Some(false)), or as the operator (None)
    fn opnd(&mut self, d: u32, sized: bool, arith: Option<bool>) -> String {
        self.with_arith(arith, |g| g.expr(d, sized))
    }

    /// a left shift: under an arithmetic operator of a 4-state design, in
    /// a concatenation. iverilog evaluates a left shift in the width of the
    /// assignment target when that is narrower than the expression, so x
    /// bits shifted above the target are lost: v5 = (u << 16) + 0 with
    /// u = 8'bx and a 16-bit v5 gives 0, while at the 32-bit width of the
    /// expression (IEEE 1364-2005 5.4.1) the sum has x operand bits and is
    /// x (5.1.5); the concatenation makes the shift self-determined
    fn lshift(&self, s: String) -> String {
        if self.arith && !self.two {
            format!("{{{s}}}")
        } else {
            s
        }
    }

    /// a shift amount: iverilog reads a part-select of all the bits of a
    /// signed vector as signed there (8'd1 << s[2:0] with s = 3'sb101
    /// gives 0, not 32; part-selects are unsigned, IEEE 1364-2005 5.5.1),
    /// so primary() makes those selects narrower
    fn amount(&mut self, d: u32, sized: bool) -> String {
        let old = self.shamt;
        self.shamt = true;
        let s = self.opnd(d, sized, Some(false));
        self.shamt = old;
        s
    }

    /// the condition of ?: — not a constant: iverilog folds a constant
    /// condition to the selected operand, which keeps its own width and
    /// signedness instead of those of both operands (IEEE 1364-2005
    /// 5.5.1): (1 ? $rtoi(-2.5) : u[0]) prints -2, not 4294967294, and
    /// (0 ? 1.5 : w) + m gives -1 for w = 0, m = 5
    fn cond(&mut self, d: u32, sized: bool) -> String {
        for _ in 0..50 {
            let c = self.opnd(d, sized, Some(false));
            if self.has_var(&c) {
                return c;
            }
        }
        self.rng.choice(&self.vars).name
    }

    /// whether `e` reads a variable, memory or real
    fn has_var(&self, e: &str) -> bool {
        e.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|t| {
                self.vars.iter().any(|v| v.name == t)
                    || self.mems.iter().any(|m| m.name == t)
                    || self.reals.iter().any(|r| r == t)
            })
    }

    /// whether an operand may have more than 64 bits of its own: a
    /// variable, a memory word or a literal that wide, or a concatenation
    fn may_be_wide(&self, e: &str) -> bool {
        if e.contains('{') {
            return true;
        }
        let b = e.as_bytes();
        for (i, _) in e.match_indices('\'') {
            let mut j = i;
            while j > 0 && b[j - 1].is_ascii_digit() {
                j -= 1;
            }
            if e[j..i].parse::<i64>().is_ok_and(|w| w > 64) {
                return true;
            }
        }
        e.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|t| {
            self.vars.iter().any(|v| v.name == t && v.width() > 64)
                || self.mems.iter().any(|m| m.name == t && m.width > 64)
        })
    }

    /// the operands of a division: cast to 64 bits when one may be wider
    /// (vvp's wide division is slow or wrong, see reference.rs); real
    /// operands make a real division and are kept
    fn div_opnds(&self, a: String, b: String) -> (String, String) {
        let real = |e: &str| {
            e.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|t| self.reals.iter().any(|r| r == t))
                || e.contains("$itor")
                || e.contains("$bitstoreal")
                || e.contains('.')
        };
        if real(&a) || real(&b) || !(self.may_be_wide(&a) || self.may_be_wide(&b)) {
            (a, b)
        } else {
            (format!("64'({a})"), format!("64'({b})"))
        }
    }

    fn expr(&mut self, d: u32, sized: bool) -> String {
        if d > 3 || self.rng.random() < 0.25 + 0.15 * d as f64 {
            return self.primary(d, sized);
        }
        let k = self.rng.randint(0, 24);
        let d1 = d + 1;
        if k <= 6 {
            let mut ops = vec![
                "+", "-", "*", "&", "|", "^", "~^", "^~", "==", "!=", "===", "!==", "<", "<=",
                ">", ">=", "&&", "||", "<<", ">>", "<<<", ">>>", "/", "%",
            ];
            if self.two {
                ops.retain(|o| !matches!(*o, "/" | "%"));
            }
            let op = self.rng.choice(&ops);
            let shift = matches!(op, "<<" | ">>" | "<<<" | ">>>");
            let arith = match op {
                "+" | "-" | "*" | "/" | "%" => Some(true),
                "&" | "|" | "^" | "~^" | "^~" => None,
                _ if shift => None,
                _ => Some(false),
            };
            let mut rhs = if shift {
                self.amount(d1, sized)
            } else {
                self.opnd(d1, sized, arith)
            };
            if shift && self.rng.random() < 0.7 {
                rhs = match self.rng.index(3) {
                    0 => self.rng.randint(0, 9).to_string(),
                    1 => {
                        let w = self.rng.choice(&[3, 4, 5, 7]);
                        self.konst(w)
                    }
                    _ => self.rng.randint(0, 70).to_string(),
                };
            }
            if self.two && shift {
                rhs = self.rng.randint(0, 70).to_string();
            }
            if sized && rhs.starts_with(|c: char| c.is_ascii_digit()) && !rhs.contains('\'') {
                rhs = format!("7'd{rhs}");
            }
            let wrap = matches!(op, "<<" | "<<<") && self.arith && !self.two;
            // (sized: the operand of a concatenation, see lshift)
            let mut lhs = self.opnd(d1, sized || wrap, arith);
            if matches!(op, "/" | "%") {
                (lhs, rhs) = self.div_opnds(lhs, rhs);
            }
            let s = format!("({lhs} {op} {rhs})");
            return if matches!(op, "<<" | "<<<") { self.lshift(s) } else { s };
        }
        match k {
            7 => {
                let op = self.rng.choice(&["/", "%"]);
                let lhs = self.opnd(d1, sized, Some(true));
                let mut opts: Vec<&str> = if self.two {
                    vec!["4'sd3", "8'd200", "3'd2"]
                } else {
                    vec!["", "1'b0", "4'sd7", "3'b101"]
                };
                if !sized {
                    if self.two {
                        opts.extend(["3", "7", "-5", "2"]);
                    } else {
                        opts.extend(["0", "-1", "3", "7", "-5"]);
                    }
                }
                let pick = self.rng.choice(&opts);
                let rhs = if pick.is_empty() {
                    self.opnd(d1, sized, Some(true))
                } else {
                    pick.to_string()
                };
                let (lhs, rhs) = self.div_opnds(lhs, rhs);
                return format!("({lhs} {op} {rhs})");
            }
            8 => {
                let base = self.opnd(d1, sized, Some(true));
                // (no negative exponents: of a base wider than 32 bits
                // iverilog gives 0, not x or 1 as IEEE 1800-2017 table 11-4
                // says)
                let e = if self.two {
                    self.rng.choice(&["2'd0", "2'd1", "2'd2", "3'd3", "3'd5"]).to_string()
                } else {
                    let i = self.rng.index(8);
                    if i == 7 {
                        let p = self.with_arith(Some(false), |g| g.primary(d, sized));
                        format!("$unsigned({p})")
                    } else if sized {
                        // (every other choice starts with a digit)
                        "4'd3".to_string()
                    } else {
                        ["0", "1", "2", "3", "5", "4'd3", "2'b11"][i].to_string()
                    }
                };
                return format!("({base} ** {e})");
            }
            9 => {
                let op = self
                    .rng
                    .choice(&["-", "~", "!", "&", "|", "^", "~&", "~|", "~^", "+"]);
                let a = match op {
                    "-" => Some(true),
                    "~" | "+" => None,
                    _ => Some(false),
                };
                return format!("({op} {})", self.opnd(d1, sized, a));
            }
            10 => {
                let c = self.cond(d1, sized);
                let a = self.expr(d1, sized);
                let b = self.expr(d1, sized);
                // (~(~b): no z bits in the second operand: with an unknown
                // condition iverilog merges z and z of the same bit to z,
                // IEEE 1364-2005 table 5-21 says x)
                let b = if self.two { b } else { format!("(~(~{b}))") };
                return format!("({c} ? {a} : {b})");
            }
            11 => {
                let n = self.rng.randint(2, 3);
                let xs: Vec<String> = (0..n).map(|_| self.opnd(d1, true, Some(false))).collect();
                return format!("{{{}}}", xs.join(", "));
            }
            12 => {
                let n = self.rng.randint(1, 4);
                return format!("{{{n}{{{}}}}}", self.opnd(d1, true, Some(false)));
            }
            13 if self.casts => return format!("$signed({})", self.expr(d1, sized)),
            14 if self.casts => return format!("$unsigned({})", self.expr(d1, sized)),
            15 if self.rtoi => {
                // (a variable in the argument: iverilog folds $rtoi of a
                // constant to a constant that stays signed in an unsigned
                // expression, ($rtoi(-2.5) >>> 1) ^ u gives ffffffff, not
                // 7fffffff; with no variable at hand, the concatenation
                // makes it unsigned)
                for _ in 0..50 {
                    let r = self.small_rexpr(0);
                    if self.has_var(&r) {
                        return format!("$rtoi({r})");
                    }
                }
                return format!("{{$rtoi({})}}", self.small_rexpr(0));
            }
            16 if !self.reals.is_empty() => {
                let a = self.with_arith(Some(false), |g| g.rexpr(d1));
                let op = self.rng.choice(&["<", ">", "==", "!=", ">=", "<="]);
                let b = self.with_arith(Some(false), |g| g.rexpr(d1));
                return format!("({a} {op} {b})");
            }
            17 => {
                let op = self.rng.choice(&["<<<", ">>>"]);
                let wrap = op == "<<<" && self.arith && !self.two;
                let a = self.expr(d1, sized || wrap);
                let s = format!("({a} {op} 6'd{})", self.rng.randint(0, 40));
                return if op == "<<<" { self.lshift(s) } else { s };
            }
            18 => {
                let v = self.rng.choice(&self.vars);
                return format!("{}[{}]", v.name, self.index_expr(&v));
            }
            19 if !self.reals.is_empty() => {
                let a = self.with_arith(Some(false), |g| g.rexpr(d1));
                return format!("(({a}) && {})", self.opnd(d1, sized, Some(false)));
            }
            _ => {}
        }
        let op = self.rng.choice(&["+", "-", "^", "&"]);
        let arith = if matches!(op, "+" | "-") { Some(true) } else { None };
        let a = self.opnd(d1, sized, arith);
        format!("({a} {op} {})", self.opnd(d1, sized, arith))
    }

    /// a real expression whose value fits an integer ($rtoi of a value out
    /// of the integer range is undefined)
    fn small_rexpr(&mut self, d: u32) -> String {
        if d > 2 || self.rng.random() < 0.4 {
            // unsigned: iverilog's $rtoi(i) of a signed i treats i as
            // unsigned
            let u: Vec<Var> = self.uvars().into_iter().filter(|u| !u.signed).collect();
            let v = if u.is_empty() {
                Var::new("1'b1", 0, 0, false)
            } else {
                self.rng.choice(&u)
            };
            if self.rng.random() < 0.3 && v.width() <= 16 {
                return v.name;
            }
            return self
                .rng
                .choice(&["0.0", "1.5", "-2.5", "0.49", "-0.5", "3.75", "999.999", "-1000.5", "7.0"])
                .into();
        }
        let a = self.small_rexpr(d + 1);
        let op = self.rng.choice(&["+", "-", "/ 2.0 +"]);
        format!("({a} {op} {})", self.small_rexpr(d + 1))
    }

    fn rexpr(&mut self, d: u32) -> String {
        if d > 3 || self.rng.random() < 0.3 + 0.15 * d as f64 {
            let k = self.rng.random();
            if k < 0.5 {
                return self.rng.choice(&self.reals);
            }
            if k < 0.8 {
                return self.real_const();
            }
            let v = self.rng.choice(&self.uvars());
            // ($itor only of operands of at most 32 bits, and not of an
            // unsigned 32-bit one: iverilog converts it to integer first)
            if (v.width() <= 31 || v.signed && v.width() == 32)
                && (self.two || self.rng.random() < 0.5)
            {
                return format!("$itor({})", v.name);
            }
            return v.name;
        }
        match self.rng.randint(0, 6) {
            0..=2 => {
                let a = self.rexpr(d + 1);
                let op = self.rng.choice(&["+", "-", "*"]);
                format!("({a} {op} {})", self.rexpr(d + 1))
            }
            3 => {
                let a = self.rexpr(d + 1);
                format!("({a} / {})", self.rng.choice(&["2.0", "3.0", "-4.0", "0.25", "7"]))
            }
            4 => format!("(-({}))", self.rexpr(d + 1)),
            5 => {
                let mut c = self.cond(d + 1, false);
                // (a known condition: of reals with an x condition IEEE
                // 1364-2005 5.1.13 says 0.0; iverilog gives the operand
                // when both are equal)
                if !self.two {
                    c = format!("(({c}) === 1'b1)");
                }
                let a = self.rexpr(d + 1);
                format!("({c} ? {a} : {})", self.rexpr(d + 1))
            }
            _ => {
                let e = self.opnd(d + 2, false, Some(false));
                let a = self.rexpr(d + 1);
                let e = if self.two { e } else { format!("$unsigned({e})") };
                format!("({a} + ({e} % 1000000))")
            }
        }
    }

    // ------------------------------------------------------------ formats

    fn int_fmt(&mut self) -> &'static str {
        self.rng.choice(&[
            "%b", "%o", "%d", "%h", "%x", "%0d", "%0b", "%0h", "%5d", "%0o", "%3d", "%12d", "%d",
            "%h", "%b", "%D", "%H", "%B", "%O", "%10h", "%1d", "%0x",
        ])
    }

    fn real_fmt(&mut self) -> &'static str {
        self.rng.choice(&[
            "%f", "%e", "%g", "%0.3f", "%10.4f", "%.2e", "%12.3g", "%0f", "%-8.2f|", "%f",
        ])
    }

    // ------------------------------------------------------------ sections

    fn init_vars(&mut self, lines: &mut Vec<String>) {
        for v in self.vars.clone() {
            if self.two || self.rng.random() < 0.9 {
                lines.push(format!("    {} = {};", v.name, self.konst(v.width())));
            }
        }
        for x in self.reals.clone() {
            lines.push(format!("    {x} = {};", self.real_const()));
        }
        for m in self.mems.clone() {
            for i in m.lo..=m.hi {
                if self.two || self.rng.random() < 0.8 {
                    lines.push(format!("    {}[{i}] = {};", m.name, self.konst(m.width)));
                }
            }
        }
    }

    fn expr_section(&mut self, n: i64) -> Vec<String> {
        let mut lines = vec!["  initial begin".to_string()];
        self.init_vars(&mut lines);
        for _ in 0..n {
            let k = self.rng.random();
            let t = self.tag();
            if k < 0.4 {
                let e = self.expr(0, false);
                let f = self.int_fmt();
                lines.push(format!("    $display(\"{t} {f}\", {e});"));
            } else if k < 0.7 {
                let tv = self.rng.choice(&self.vars).name;
                let e = self.expr(0, false);
                let f = self.int_fmt();
                lines.push(format!("    {tv} = {e};"));
                lines.push(format!("    $display(\"{t} {f} %b\", {tv}, {tv});"));
            } else if k < 0.78 && !self.reals.is_empty() {
                let rv = self.rng.choice(&self.reals);
                let e = self.rexpr(0);
                let f = self.real_fmt();
                lines.push(format!("    {rv} = {e};"));
                lines.push(format!("    $display(\"{t} {f}\", {rv});"));
            } else if k < 0.84 && !self.reals.is_empty() {
                // (reals assigned only to variables of at most 64 bits:
                // iverilog turns -0.001 into -2**64 in 65 bits)
                let small: Vec<Var> = self.vars.iter().filter(|v| v.width() <= 64).cloned().collect();
                let tv = if small.is_empty() {
                    self.rng.choice(&self.vars)
                } else {
                    self.rng.choice(&small)
                };
                let e = self.rexpr(0);
                lines.push(format!("    {} = {e};", tv.name));
                lines.push(format!("    $display(\"{t} %b\", {});", tv.name));
            } else if k < 0.9 {
                // a real format of an integer expression and vice versa
                // (no real formats of $rtoi: iverilog prints the integer as
                // unsigned; none of signed arguments: iverilog often drops
                // the sign, $display("%f", $signed(u)) shows 254.0 for
                // u = 8'hfe)
                let mut e = self.expr(0, false);
                while e.contains("$rtoi") || e.starts_with("$signed(") {
                    e = self.expr(0, false);
                }
                let f = self.rng.choice(&["%e", "%f", "%g", "%0.2f"]);
                lines.push(format!("    $display(\"{t} {f}\", $unsigned({e}));"));
            } else if k < 0.93 {
                let c = self.case_stmt(&t);
                lines.push(c);
            } else if k < 0.96 && !self.mems.is_empty() {
                let m = self.rng.choice(&self.mems);
                let i = self.mem_index(&m);
                let e = self.expr(0, false);
                lines.push(format!("    {}[{i}] = {e};", m.name));
                let (a, b) = (self.rng.randint(m.lo, m.hi), self.rng.randint(m.lo, m.hi));
                lines.push(format!(
                    "    $display(\"{t} %b %b\", {0}[{a}], {0}[{b}]);",
                    m.name
                ));
            } else if k < 0.98 && !self.tasks.is_empty() {
                let a = self.rng.index(self.vars.len());
                let mut b = self.rng.index(self.vars.len());
                if self.vars.len() > 1 {
                    while b == a {
                        b = self.rng.index(self.vars.len());
                    }
                }
                let (a, b) = (self.vars[a].name.clone(), self.vars[b].name.clone());
                let e = self.expr(0, false);
                lines.push(format!("    tk({e}, {a}, {b});"));
                lines.push(format!("    $display(\"{t} %h %h\", {a}, {b});"));
            } else {
                let tv = self.rng.choice(&self.vars).name;
                let op = self
                    .rng
                    .choice(&["+", "-", "*", "&", "|", "^", "<<", ">>", ">>>"]);
                let e = if matches!(op, "<<" | ">>" | ">>>") {
                    self.amount(0, false)
                } else {
                    let a = matches!(op, "+" | "-" | "*").then_some(true);
                    self.opnd(0, false, a)
                };
                lines.push(format!("    {tv} = {tv} {op} {e};"));
                lines.push(format!("    $display(\"{t} %h\", {tv});"));
            }
        }
        lines.push("  end".into());
        lines
    }

    fn case_stmt(&mut self, t: &str) -> String {
        let t = t.to_string();
        self.case_with(&mut |_, i| format!("$display(\"{t} item{i}\");"), &format!("$display(\"{t} default\");"))
            .replace("\n", "\n      ")
            .replacen("case", "    case", 1)
    }

    /// a case statement whose items assign `lhs` (`lhs` = "q <=", say)
    fn case_items(&mut self, lhs: &str) -> String {
        let l = lhs.to_string();
        let mut item = |g: &mut Gen, _| format!("{l} {};", g.expr(1, false));
        let def = item(self, 0);
        self.case_with(&mut item, &def).replace('\n', " ")
    }

    /// a case statement with item bodies from `item` (given its number)
    fn case_with(&mut self, item: &mut dyn FnMut(&mut Gen, i64) -> String, def: &str) -> String {
        let kw = if !self.two {
            self.rng.choice(&["case", "casez", "casex"])
        } else {
            self.rng.choice(&["case", "casez"])
        };
        let mut sel = self.expr(0, false);
        let w = self.rng.choice(&[2, 3, 4, 5, 8]);
        let mut items = Vec::new();
        let mut used = std::collections::HashSet::new();
        for i in 0..self.rng.randint(1, 4) {
            let set = if kw == "case" && self.two {
                "01"
            } else if self.two {
                "01?"
            } else if kw != "case" {
                "01xz?"
            } else {
                "01xz"
            };
            let pat: String = (0..w).map(|_| self.rng.char_of(set)).collect();
            if !used.insert(pat.clone()) {
                continue;
            }
            items.push(format!("{w}'b{pat}: {}", item(self, i)));
        }
        if self.rng.random() < 0.6 {
            items.push(format!("default: {def}"));
        }
        // iverilog matches a signed selector narrower than the items
        // wrongly, even through $unsigned (case (s) with s = 3'sb111 misses
        // 5'b00111; case ($unsigned(s)) with s = 2'sb11 matches 5'b01111
        // and 5'b00111); a concatenation makes the selector unsigned
        // instead. A selector with an unsized operand has no width in a
        // concatenation: a 32-bit cast is as wide as any item
        sel = if has_unsized(&sel) { format!("32'({sel})") } else { format!("{{{sel}}}") };
        format!("{kw} ($unsigned({sel}))\n{}\nendcase", items.join("\n"))
    }
}

/// whether an expression may have an unsized literal ('d5, 'bz, '1, 15) as
/// an operand (bare numbers of selects count too)
fn has_unsized(e: &str) -> bool {
    let b = e.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    (0..b.len()).any(|i| {
        let prev = if i > 0 { b[i - 1] } else { b' ' };
        if b[i] == b'\'' {
            return !prev.is_ascii_digit();
        }
        if !b[i].is_ascii_digit() || word(prev) || prev == b'\'' {
            return false;
        }
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        j == b.len() || b[j] != b'\''
    })
}

fn sg(s: bool) -> &'static str {
    if s {
        " signed"
    } else {
        ""
    }
}

/// a signal of gen_nets: the times after an input change at which it may
/// change (earliest, latest)
#[derive(Clone)]
struct Sig {
    var: Var,
    amin: i64,
    amax: i64,
}

/// the signals a driver with delays (dmin, dmax) may read, with at most
/// `limit` as their latest change. A delayed driver reads signals that all
/// change at one known time: iverilog re-schedules a pending update of a
/// delayed net whenever its inputs change, even if the new value equals
/// the pending one, so n = #2 f(a, b) with a changing at 50 and b at 51
/// and f(a, b) unchanged at 51 updates at 53, not at 52 (IEEE 1364-2005
/// 6.1.3 schedules on a change of the value)
fn net_sources(r: &mut Rng, sig: &[Sig], limit: i64, delayed: bool) -> Vec<Sig> {
    let ok: Vec<Sig> = sig.iter().filter(|x| x.amax <= limit).cloned().collect();
    if !delayed {
        return ok;
    }
    let exact: Vec<&Sig> = ok.iter().filter(|x| x.amin == x.amax).collect();
    let t = exact[r.index(exact.len())].amin;
    ok.into_iter().filter(|x| x.amin == t && x.amax == t).collect()
}

/// (earliest, latest) change of a driver with delays (dmin, dmax) of
/// `src`
fn net_arrival(src: &[Sig], dmin: i64, dmax: i64) -> (i64, i64) {
    let lo = src.iter().map(|x| x.amin).min().unwrap_or(0);
    let hi = src.iter().map(|x| x.amax).max().unwrap_or(0);
    (lo + dmin, hi + dmax)
}

/// Continuous assignments and gates with delays, nets with several drivers
/// and strengths. Inputs change every 10 time units; all paths are shorter
/// than 9, so values sampled at 10k+9 are settled.
fn gen_nets(rng: Rng, two: bool) -> String {
    let mut g = Gen::new(rng, two);
    let ni = g.rng.randint(2, 5) as usize;
    let (mut decl, mut items): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut sig: Vec<Sig> = Vec::new();
    for i in 0..ni {
        let w = g.rng.choice(&[1, 2, 3, 4, 5, 8, 12, 16, 33]);
        let s = g.rng.random() < 0.3 && w > 1;
        decl.push(format!("reg{} [{}:0] i{i};", sg(s), w - 1));
        sig.push(Sig {
            var: Var::new(format!("i{i}"), w - 1, 0, s),
            amin: 0,
            amax: 0,
        });
    }
    let mut outs: Vec<String> = Vec::new();
    // a delay of at most maxd: (text, shortest delay, longest delay);
    // three: rise, fall and turn-off; vec: a vector net, one delay only
    // (for a new value with some x or z bits IEEE 1364-2005 6.1.3 says
    // rise, iverilog takes the longest delay of the bits; Talos follows
    // the LRM, tests/e2/vec_net_delay_xz.sv)
    // (no zero delays: whether a net glitches within a time step depends
    // on the evaluation order)
    let delay = |r: &mut Rng, maxd: i64, three: bool, vec: bool| -> (String, i64, i64) {
        let k = r.random();
        if k < 0.3 || maxd <= 0 {
            return (String::new(), 0, 0);
        }
        if k < 0.6 || vec {
            let d = r.randint(1, maxd);
            return (format!("#{d} "), d, d);
        }
        if k < 0.85 || !three {
            let (a, b) = (r.randint(1, maxd), r.randint(1, maxd));
            return (format!("#({a}, {b}) "), a.min(b), a.max(b));
        }
        let (a, b, c) = (r.randint(1, maxd), r.randint(1, maxd), r.randint(1, maxd));
        (format!("#({a}, {b}, {c}) "), a.min(b).min(c), a.max(b).max(c))
    };
    let bit = |r: &mut Rng, src: &[Sig]| -> String {
        let x = &src[r.index(src.len())].var;
        if x.msb > x.lsb {
            format!("{}[{}]", x.name, r.randint(x.lsb, x.msb))
        } else {
            x.name.clone()
        }
    };
    let vars = |src: &[Sig]| src.iter().map(|x| x.var.clone()).collect::<Vec<Var>>();
    let nn = g.rng.randint(3, 9);
    for j in 0..nn {
        let k = g.rng.random();
        let name = format!("n{j}");
        if k < 0.4 {
            // continuous assignment of an expression
            let w = g.rng.choice(&[1, 2, 4, 7, 8, 16, 32, 40]);
            let s = g.rng.random() < 0.3 && w > 1;
            let (dl, dmin, dmax) = delay(&mut g.rng, 3, true, w > 1);
            let src = net_sources(&mut g.rng, &sig, 8 - dmax, dmax > 0);
            g.vars = vars(&src);
            let mut e = g.expr(1, false);
            // (no $signed / $unsigned of a whole delayed expression:
            // iverilog drops the delay of assign #1 n = $signed(i))
            while dmax > 0 && (e.starts_with("$signed(") || e.starts_with("$unsigned(")) {
                e = g.expr(1, false);
            }
            let (amin, amax) = net_arrival(&src, dmin, dmax);
            if g.rng.random() < 0.5 {
                decl.push(format!("wire{} [{}:0] {name};", sg(s), w - 1));
                items.push(format!("assign {dl}{name} = {e};"));
            } else {
                decl.push(format!("wire{} [{}:0] {dl}{name} = {e};", sg(s), w - 1));
            }
            sig.push(Sig {
                var: Var::new(name.clone(), w - 1, 0, s),
                amin,
                amax,
            });
            outs.push(name);
        } else if k < 0.7 {
            // a gate primitive
            let mut gt = g.rng.choice(&[
                "and", "or", "nand", "nor", "xor", "xnor", "buf", "not", "bufif0", "bufif1",
                "notif0", "notif1",
            ]);
            let tri = gt.starts_with("bufif") || gt.starts_with("notif");
            if two && tri {
                gt = "xor";
            }
            let tri = gt.starts_with("bufif") || gt.starts_with("notif");
            let (dl, dmin, dmax) = delay(&mut g.rng, 2, tri, false);
            let src = net_sources(&mut g.rng, &sig, 6, dmax > 0);
            let (amin, amax) = net_arrival(&src, dmin, dmax);
            if gt == "buf" || gt == "not" {
                let n2 = format!("{name}b");
                decl.push(format!("wire [0:0] {name}, {n2};"));
                let b = bit(&mut g.rng, &src);
                items.push(format!("{gt} {dl}g{j} ({name}, {n2}, {b});"));
                sig.push(Sig {
                    var: Var::new(n2.clone(), 0, 0, false),
                    amin,
                    amax,
                });
                outs.push(n2);
            } else if tri {
                decl.push(format!("wire [0:0] {name};"));
                let (a, b) = (bit(&mut g.rng, &src), bit(&mut g.rng, &src));
                items.push(format!("{gt} {dl}g{j} ({name}, {a}, {b});"));
            } else {
                let n = g.rng.randint(2, 4);
                let ins: Vec<String> = (0..n).map(|_| bit(&mut g.rng, &src)).collect();
                decl.push(format!("wire [0:0] {name};"));
                items.push(format!("{gt} {dl}g{j} ({name}, {});", ins.join(", ")));
            }
            sig.push(Sig {
                var: Var::new(name.clone(), 0, 0, false),
                amin,
                amax,
            });
            outs.push(name);
        } else {
            // a net with several drivers
            let w = g.rng.choice(&[1, 2, 4, 8]);
            let kind = if two {
                g.rng.choice(&["wand", "wor", "triand", "trior"])
            } else {
                g.rng.choice(&[
                    "wire", "tri", "wand", "wor", "tri0", "tri1", "triand", "trior", "wire", "tri",
                ])
            };
            decl.push(format!("{kind} [{}:0] {name};", w - 1));
            // iverilog resolves wor n = $unsigned(a) with another delayed
            // driver wrongly
            g.casts = false;
            let (mut amin, mut amax) = (i64::MAX, 0);
            let nd = g.rng.randint(2, 3);
            let plain = kind == "wire" || kind == "tri";
            // highz strengths only with two drivers and no pull of the net
            // type: iverilog resolves SuL + Pu0 + Pu1 to 0, not x
            let hz = nd == 2 && plain;
            let mut any_st = false;
            for _ in 0..nd {
                let mut st = String::new();
                // no strengths on tri0/tri1: their pull is a third driver;
                // drive strengths only with two drivers: iverilog combines
                // three in order, so (pull1, pull0) 0 + (weak1, strong0) x +
                // pullup gives St0..Pu0 = 0; combined in any order (IEEE
                // 1364-2005 7.11) Pu0 and Pu1 make the result range
                // St0..Pu1 = x, which Talos gives
                if !two && plain && nd == 2 && g.rng.random() < 0.6 {
                    let mut s1v = vec!["supply1", "strong1", "pull1", "weak1"];
                    if hz {
                        s1v.push("highz1");
                    }
                    let s1 = g.rng.choice(&s1v);
                    let mut s0v = vec!["supply0", "strong0", "pull0", "weak0"];
                    if s1 != "highz1" && hz {
                        s0v.push("highz0");
                    }
                    let s0 = g.rng.choice(&s0v);
                    st = format!("({s1}, {s0}) ");
                    any_st = true;
                }
                let (dl, dmin, dmax) = delay(&mut g.rng, 2, true, w > 1);
                let src = net_sources(&mut g.rng, &sig, 5, dmax > 0);
                g.vars = vars(&src);
                let mut e = g.expr(1, false);
                if !two && g.rng.random() < 0.6 {
                    let cb = bit(&mut g.rng, &src);
                    // a known condition: iverilog merges z and z of an
                    // unknown condition to z, IEEE 1364-2005 table 5-21
                    // says x
                    let zs: String = (0..w).map(|_| g.rng.char_of("zzz01x")).collect();
                    e = format!("({cb} === 1'b1) ? {e} : {w}'b{zs}");
                }
                if !st.is_empty() {
                    // (cast to the net width: iverilog resolves (weak1,
                    // strong0) 16'hffff on a 2-bit tri against strong 0 as
                    // StX)
                    e = format!("{w}'({e})");
                }
                items.push(format!("assign {st}{dl}{name} = {e};"));
                let (lo, hi) = net_arrival(&src, dmin, dmax);
                amin = amin.min(lo);
                amax = amax.max(hi);
            }
            // a pullup/pulldown is a third driver: none with strengths
            if !two && !any_st && plain && g.rng.random() < 0.3 {
                let p = g.rng.choice(&["pullup", "pulldown"]);
                items.push(format!("{p} ({name}[0]) ;"));
            }
            g.casts = true;
            sig.push(Sig {
                var: Var::new(name.clone(), w - 1, 0, false),
                amin,
                amax,
            });
            outs.push(name);
        }
    }
    let mut stim = vec!["  initial begin".to_string()];
    let inputs: Vec<Var> = sig[..ni].iter().map(|x| x.var.clone()).collect();
    for x in &inputs {
        stim.push(format!("    {} = {};", x.name, g.konst(x.msb + 1)));
    }
    for _ in 0..g.rng.randint(4, 10) {
        stim.push("    #10;".into());
        for x in &inputs {
            if g.rng.random() < 0.6 {
                stim.push(format!("    {} = {};", x.name, g.konst(x.msb + 1)));
            }
        }
    }
    stim.push("    #10 $finish;".into());
    stim.push("  end".into());
    let fmt = vec!["%b"; outs.len()].join(" ");
    let samp = vec![
        "  initial begin".to_string(),
        "    #19;".into(),
        "    forever begin".into(),
        format!("      $display(\"N %0t {fmt}\", $time, {});", outs.join(", ")),
        "      #10;".into(),
        "    end".into(),
        "  end".into(),
    ];
    let mut mon = Vec::new();
    if !two {
        let k = (g.rng.randint(1, 3) as usize).min(outs.len());
        let ms = g.rng.sample(&outs, k);
        // from time 10: before the first updates of delayed drivers, the
        // nets of iverilog show their drivers' inputs, not x (IEEE
        // 1364-2005 4.6: drivers start at x)
        mon.push(format!(
            "  initial #10 $monitor(\"M %0t {}\", $time, {});",
            vec!["%b"; ms.len()].join(" "),
            ms.join(", ")
        ));
    }
    let mut src = vec!["module top;".to_string()];
    src.extend(decl.iter().map(|d| format!("  {d}")));
    src.extend(items.iter().map(|i| format!("  {i}")));
    src.extend(stim);
    src.extend(samp);
    src.extend(mon);
    src.push("endmodule".into());
    src.push(String::new());
    src.join("\n")
}

/// Clocked processes that communicate through nonblocking assignments,
/// some with intra-assignment delays; inputs change between clock edges.
fn gen_clocked(rng: Rng, two: bool) -> String {
    let mut g = Gen::new(rng, two);
    let mut decl: Vec<String> = vec!["reg clk = 0;".into(), "always #5 clk = ~clk;".into()];
    let mut items: Vec<String> = Vec::new();
    let (ni, nq) = (g.rng.randint(1, 3), g.rng.randint(2, 6));
    let mut sig = Vec::new();
    for i in 0..ni {
        let w = g.rng.choice(&[1, 3, 4, 8, 16, 33]);
        let s = g.rng.random() < 0.3 && w > 1;
        decl.push(format!("reg{} [{}:0] i{i};", sg(s), w - 1));
        sig.push(Var::new(format!("i{i}"), w - 1, 0, s));
    }
    let mut qs = Vec::new();
    for i in 0..nq {
        let w = g.rng.choice(&[1, 2, 4, 8, 12, 32, 64, 65]);
        let s = g.rng.random() < 0.3 && w > 1;
        let init = if two || g.rng.random() < 0.7 {
            format!(" = {}", g.konst(w))
        } else {
            String::new()
        };
        decl.push(format!("reg{} [{}:0] q{i}{init};", sg(s), w - 1));
        qs.push(Var::new(format!("q{i}"), w - 1, 0, s));
    }
    let mem = g.rng.random() < 0.4;
    if mem {
        decl.push(format!("reg [7:0] mem [0:{}];", 2 * nq - 1));
        decl.push("integer k;".into());
        items.push(format!(
            "initial for (k = 0; k < {}; k = k + 1) mem[k] = k * 37;",
            2 * nq
        ));
    }
    g.vars = sig.iter().chain(&qs).cloned().collect();
    // combinational processes: read inputs and clocked variables, written
    // only here, read by the clocked processes at the next edge; `kick`
    // wakes them all at time 1, after the races of time 0
    decl.push("reg kick = 0;".into());
    items.push("initial #1 kick = 1;".into());
    for c in 0..g.rng.randint(0, 3) {
        let w = g.rng.choice(&[1, 4, 8, 16, 33]);
        let name = format!("c{c}");
        decl.push(format!("reg [{}:0] {name};", w - 1));
        let mut body = Vec::new();
        let k = g.rng.random();
        if k < 0.3 {
            body.push(format!("{name} = {};", g.expr(1, false)));
        } else if k < 0.55 {
            let (c1, e) = (g.expr(2, false), g.expr(1, false));
            body.push(format!("if ({c1}) {name} = {e};"));
            body.push(format!("else {name} = {};", g.expr(1, false)));
        } else if k < 0.8 {
            decl.push(format!("integer j{c};"));
            body.push(format!("{name} = {};", g.konst(w)));
            body.push(format!(
                "for (j{c} = 0; j{c} < {}; j{c} = j{c} + 1)",
                g.rng.randint(1, 8)
            ));
            let o1 = g.rng.choice(&["+", "^", "<<", "-"]);
            let o2 = g.rng.choice(&["^", "+", "|"]);
            let a = if o1 == "<<" {
                Some(false)
            } else {
                Some(o1 != "^" || o2 == "+")
            };
            let e = if o1 == "<<" { g.amount(2, false) } else { g.opnd(2, false, a) };
            let mut l = format!("({name} {o1} {e})");
            if o1 == "<<" && o2 == "+" {
                // (see Gen::lshift)
                g.arith = true;
                l = g.lshift(l);
                g.arith = false;
            }
            body.push(format!("  {name} = {l} {o2} j{c};"));
        } else {
            body.push(format!("casez ({} & 7)", g.expr(2, false)));
            body.push(format!("  3'b0?1: {name} = {};", g.expr(1, false)));
            body.push(format!("  3'b1?0, 3'b010: {name} = {};", g.expr(1, false)));
            body.push(format!("  default: {name} = {};", g.expr(1, false)));
            body.push("endcase".into());
        }
        decl.push(format!("reg kd{c};"));
        items.push("always @* begin".into());
        items.push(format!("  kd{c} = kick;"));
        items.extend(body.iter().map(|l| format!("  {l}")));
        items.push("end".into());
        g.vars.push(Var::new(name, w - 1, 0, false));
    }
    let rst = g.rng.random() < 0.4;
    if rst {
        decl.push("reg rst_n;".into());
    }
    for (i, q) in qs.iter().enumerate() {
        let mut lines: Vec<String> = Vec::new();
        let dl = g.rng.choice(&["", "", "#1 ", "#2 ", "#3 "]);
        let k = g.rng.random();
        let qn = &q.name;
        if k < 0.4 {
            lines.push(format!("{qn} <= {dl}{};", g.expr(1, false)));
        } else if k < 0.7 {
            let (c, e) = (g.expr(2, false), g.expr(1, false));
            lines.push(format!("if ({c}) {qn} <= {dl}{e};"));
            lines.push(format!("else {qn} <= {};", g.expr(1, false)));
        } else if k < 0.85 {
            lines.push(format!("case ({} & 3)", g.expr(2, false)));
            for c in 0..3 {
                lines.push(format!("  {c}: {qn} <= {dl}{};", g.expr(1, false)));
            }
            lines.push(format!("  default: {qn} <= {qn} + 1;"));
            lines.push("endcase".into());
        } else {
            // a blocking temporary feeding the nonblocking assignment
            lines.push(format!("t{i} = {};", g.expr(1, false)));
            lines.push(format!("{qn} <= {dl}t{i} ^ {};", g.expr(1, false)));
            decl.push(format!("reg [15:0] t{i};"));
        }
        if mem && g.rng.random() < 0.4 {
            // each process writes its own words: no write-write races
            lines.push(format!("mem[({qn} & 1) + {}] <= {};", 2 * i, g.expr(1, false)));
            lines.push(format!(
                "{qn} <= mem[$unsigned({}) % {}];",
                g.expr(2, false),
                2 * nq
            ));
        }
        let mut sens = "posedge clk".to_string();
        if rst && g.rng.random() < 0.6 {
            sens += " or negedge rst_n";
            let mut l = vec![
                format!("if (!rst_n) {qn} <= {};", g.konst(q.msb + 1)),
                "else begin".into(),
            ];
            l.extend(lines.iter().map(|x| format!("  {x}")));
            l.push("end".into());
            lines = l;
        }
        items.push(format!("always @({sens}) begin"));
        items.extend(lines.iter().map(|l| format!("  {l}")));
        items.push("end".into());
    }
    let mut stim = vec!["  initial begin".to_string()];
    if rst {
        stim.push("    rst_n = 1;".into());
    }
    for x in &sig {
        stim.push(format!("    {} = {};", x.name, g.konst(x.msb + 1)));
    }
    stim.push("    #2;".into());
    for _ in 0..g.rng.randint(5, 12) {
        for x in &sig {
            if g.rng.random() < 0.6 {
                stim.push(format!("    {} = {};", x.name, g.konst(x.msb + 1)));
            }
        }
        if rst && g.rng.random() < 0.2 {
            stim.push(format!("    rst_n = {};", g.rng.choice(&[0, 1, 1])));
        }
        stim.push("    #10;".into());
    }
    stim.push("    $finish;".into());
    stim.push("  end".into());
    let names: Vec<&str> = qs.iter().map(|q| q.name.as_str()).collect();
    let fmts: Vec<&str> = names
        .iter()
        .map(|_| g.rng.choice(&["%h", "%b", "%d", "%0d", "%o"]))
        .collect();
    let mut samp = vec![format!(
        "  always @(negedge clk) $display(\"C %0t {}\", $time, {});",
        fmts.join(" "),
        names.join(", ")
    )];
    if g.rng.random() < 0.5 {
        samp.push(format!(
            "  always @(posedge clk) $strobe(\"S %0t %h\", $time, {});",
            g.rng.choice(&names)
        ));
    }
    let mut src = vec!["module top;".to_string()];
    src.extend(decl.iter().map(|d| format!("  {d}")));
    src.extend(items.iter().map(|i| format!("  {i}")));
    src.extend(stim);
    src.extend(samp);
    src.push("endmodule".into());
    src.push(String::new());
    src.join("\n")
}

/// Parameters with overrides (ordered, named, defparam), localparams from
/// constant functions, generate loops and if/case, hierarchical reads,
/// timescales with %t / $timeformat, $display formats of strings and
/// characters.
fn gen_struct(rng: Rng, two: bool) -> String {
    let mut g = Gen::new(rng, two);
    let r = &mut g.rng;
    let ops = ["^", "&", "|", "+", "-"];
    let (o1, o2, o3) = (r.choice(&ops), r.choice(&ops), r.choice(&ops));
    let unit = r.choice(&["1ns/1ps", "10ns/1ns", "1us/10ns", "1ps/1ps", "100ps/10ps"]);
    let sub = format!(
        "`timescale {unit}
module sub #(parameter W = 4, parameter [7:0] K = 3, parameter signed [7:0] S = -2, parameter real R = 1.5)
            (input [W-1:0] a, input [W-1:0] b, output [W-1:0] y, output [W:0] z, output [7:0] c);
  function integer clog2f(input integer v);
    integer t;
    begin
      clog2f = 0;
      for (t = v - 1; t > 0; t = t >> 1) clog2f = clog2f + 1;
    end
  endfunction
  localparam L = clog2f(W + K) + 1;
  localparam [W-1:0] M = {{W{{1'b1}}}} >> (K % W);
  localparam integer RI = R * 4;
  genvar i;
  generate
    for (i = 0; i < W; i = i + 1) begin : g
      if (i % 2 == K % 2) begin : e
        assign y[i] = a[i] {o1} b[(i + K) % W];
      end else begin : o
        wire t = a[(i + 1) % W] {o2} ~b[i];
        assign y[i] = t;
      end
    end
    if (W > 4) begin : gbig
      assign z = a {o3} b + L + S;
    end else begin : gsmall
      assign z = {{1'b0, a}} - b - S;
    end
    case (K % 3)
      0: begin : c0 assign c = M + RI; end
      1: begin : c1 assign c = {{L[3:0], M}}; end
      default: begin : c2 assign c = S >>> 1; end
    endcase
  endgenerate
endmodule
"
    );
    let mut insts = Vec::new();
    let mut decl = Vec::new();
    let n = g.rng.randint(2, 4);
    for j in 0..n {
        let r = &mut g.rng;
        let mut w = r.choice(&[2, 3, 4, 5, 7, 9]);
        let k = r.randint(0, 12);
        let sv = r.randint(-100, 100);
        let rv = r.choice(&["0.5", "2.25", "-1.75", "3.0"]);
        let style = r.random();
        let ov = if style < 0.3 {
            format!("#({w}, {k})")
        } else if style < 0.6 {
            format!("#(.W({w}), .S({sv}), .R({rv}))")
        } else if style < 0.8 {
            // (the defaults: W = 4, K = 3)
            w = 4;
            String::new()
        } else {
            decl.push(format!("defparam u{j}.W = {w};"));
            decl.push(format!("defparam u{j}.K = {k};"));
            String::new()
        };
        decl.push(format!("reg [{}:0] a{j}, b{j};", w - 1));
        decl.push(format!("wire [{}:0] y{j};", w - 1));
        decl.push(format!("wire [{w}:0] z{j};"));
        decl.push(format!("wire [7:0] c{j};"));
        insts.push(format!(
            "sub {ov} u{j} (.a(a{j}), .b(b{j}), .y(y{j}), .z(z{j}), .c(c{j}));"
        ));
    }
    let tunit = g.rng.choice(&["1ns/1ps", "1ns/100ps", "10ps/1ps", "1us/1ns"]);
    let mut stim = vec!["  initial begin".to_string()];
    // ($timeformat with ps or fs units: iverilog truncates %t of integer
    // times that it shows with fewer digits than they have, 155ps to 0.1 ns,
    // Talos rounds to 0.2 ns)
    if g.rng.random() < 0.5 {
        let r = &mut g.rng;
        let u = r.choice(&[-12, -15]);
        let p = r.randint(0, 3);
        let s = r.choice(&["ns", "ps", "u", ""]);
        let mw = r.randint(0, 15);
        stim.push(format!("    $timeformat({u}, {p}, \" {s}\", {mw});"));
    }
    for _ in 0..g.rng.randint(2, 5) {
        for j in 0..n {
            let (a, b) = (g.konst(9), g.konst(9));
            stim.push(format!("    a{j} = {a}; b{j} = {b};"));
        }
        let d = g.rng.choice(&["1", "2.5", "0.75", "10", "3.333"]);
        stim.push(format!("    #{d};"));
        for j in 0..n {
            stim.push(format!(
                "    $display(\"S %t %0t %d %b %h %0d %0d %0d %0d\", $time, $realtime, {j}, y{j}, z{j}, c{j}, u{j}.L, u{j}.M, u{j}.RI);"
            ));
        }
        let k = g.rng.random();
        let r = &mut g.rng;
        if k < 0.4 {
            let (c1, c2) = (r.randint(65, 90), r.randint(97, 122));
            stim.push(format!(
                "    $display(\"P %c%c %s|%5s|%-6s|%0s\", 8'd{c1}, 7'd{c2}, \"ab\", \"c\", \"de\", \"\");"
            ));
        } else if k < 0.7 {
            let t = r.choice(&["1.5", "10", "$time", "$realtime", "2"]);
            stim.push(format!(
                "    $display(\"Q %t %10t %-10t|%f %e\", {t}, $time, $time, $realtime, $realtime);"
            ));
        } else {
            stim.push(format!(
                "    $display(\"R %0d %0d %d %d\", $bits(y0), $bits(z{}), u0.W, u{}.K);",
                n - 1,
                n - 1
            ));
        }
    }
    stim.push("    $finish;".into());
    stim.push("  end".into());
    let mut src = vec![sub, format!("`timescale {tunit}"), "module top;".into()];
    src.extend(decl.iter().map(|d| format!("  {d}")));
    src.extend(insts.iter().map(|i| format!("  {i}")));
    src.extend(stim);
    src.push("endmodule".into());
    src.push(String::new());
    src.join("\n")
}

/// Expression checks in processes the JIT compiles (the expression
/// designs check them in an initial block, which runs once and stays
/// interpreted): clocked processes with nonblocking assignments, always @*
/// and continuous assignments, which read variables the testbench changes
/// between clock edges. Timeline of a cycle: inputs change at 10k + 7, the
/// clock rises at 10k + 12 and the results are shown at 10k + 15, all in
/// one thread; the processes communicate only through nonblocking
/// assignments, so the design is race-free.
fn gen_procs(rng: Rng, two: bool) -> String {
    let mut g = Gen::new(rng, two);
    let nv = g.rng.randint(3, 7);
    g.declare(nv, 0);
    g.declare_extras();
    // (tasks only in the expression designs; few processes the JIT does
    // not compile: recursive functions, $rtoi)
    g.tasks.clear();
    if g.rng.random() < 0.8 {
        g.funcs.retain(|f| !matches!(f, Func::Fr | Func::Fib));
        g.rtoi = false;
    }
    let mut decl: Vec<String> = vec!["reg clk = 0;".into(), "reg kick = 0;".into()];
    let mut items: Vec<String> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    let n = g.rng.randint(4, 12);
    for i in 0..n {
        let w = g.rng.choice(&[1, 2, 4, 7, 8, 13, 16, 31, 32, 33, 48, 64, 65, 100]);
        // (no 1-bit signed vectors: iverilog's %d field width of x is 1)
        let s = w > 1 && g.rng.random() < 0.4;
        let ty = format!("{}[{}:0]", if s { "signed " } else { "" }, w - 1);
        let k = g.rng.random();
        let name;
        if k < 0.45 {
            name = format!("q{i}");
            // (initialized in 2-state designs: Talos's 2-state x is 0)
            let init = if two || g.rng.random() < 0.3 { format!(" = {}", g.konst(w)) } else { String::new() };
            decl.push(format!("reg {ty} {name}{init};"));
            let body = match g.rng.index(7) {
                0 => format!("{name} <= {};", g.expr(0, false)),
                1 | 2 => format!("{name} <= {};", g.simple()),
                3 if w > 2 => {
                    // several nonblocking assignments: the last one wins,
                    // bit by bit
                    let (a, b) = (g.rng.randint(0, w - 1), g.rng.randint(0, w - 1));
                    let (e1, e2) = (g.expr(1, false), g.simple());
                    let c = g.cond(1, false);
                    let e3 = g.expr(1, false);
                    format!(
                        "begin {name} <= {e1}; {name}[{}:{}] <= {e2}; if ({c}) {name}[{}] <= {e3}; end",
                        a.max(b),
                        a.min(b),
                        g.rng.randint(0, w - 1)
                    )
                }
                4 => {
                    let c = g.cond(1, false);
                    let (a, b) = (g.expr(0, false), g.expr(0, false));
                    format!("if ({c}) {name} <= {a}; else {name} <= {b};")
                }
                _ => {
                    let c = g.case_items(&format!("{name} <="));
                    format!("begin {name} <= {}; {c} end", g.expr(1, false))
                }
            };
            items.push(format!("always @(posedge clk) {body}"));
        } else if k < 0.7 {
            name = format!("w{i}");
            let e = if g.rng.random() < 0.4 { g.simple() } else { g.expr(0, false) };
            if g.rng.random() < 0.5 {
                decl.push(format!("wire {ty} {name} = {e};"));
            } else {
                decl.push(format!("wire {ty} {name};"));
                items.push(format!("assign {name} = {e};"));
            }
        } else {
            // (kick wakes it at time 1, after the initial values: an always @*
            // that never runs keeps x)
            name = format!("c{i}");
            decl.push(format!("reg {ty} {name};"));
            decl.push(format!("reg k{i};"));
            let body = if g.rng.random() < 0.6 {
                let e = if g.rng.random() < 0.4 { g.simple() } else { g.expr(0, false) };
                format!("{name} = {e};")
            } else {
                let c = g.case_items(&format!("{name} ="));
                format!("{name} = {}; {c}", g.expr(1, false))
            };
            items.push(format!("always @* begin k{i} = kick; {body} end"));
        }
        shown.push(name);
    }
    // a bank of single operators on two variables (often the same one),
    // mostly signed: a < b and a <= b differ only for equal operands
    if g.rng.random() < 0.7 {
        let clocked = g.rng.random() < 0.5;
        let mut body = Vec::new();
        for i in 0..g.rng.randint(4, 10) {
            let w = g.rng.choice(&[1, 4, 8, 16, 32, 33, 64]);
            let s = w > 1 && g.rng.random() < 0.5;
            let ty = format!("{}[{}:0]", if s { "signed " } else { "" }, w - 1);
            let name = format!("b{i}");
            let a = g.rng.choice(&g.vars).name;
            let b = if g.rng.random() < 0.25 { a.clone() } else { g.rng.choice(&g.vars).name };
            let mut ops = vec![
                "<", "<=", ">", ">=", "/", "%", "*", "+", "-", "==", "&", "|", "^", "<", "<=", ">",
                ">=", "/", "%",
            ];
            if two {
                ops.retain(|o| !matches!(*o, "/" | "%"));
            }
            let op = g.rng.choice(&ops);
            let (a, b) = if g.rng.random() < 0.6 {
                (format!("$signed({a})"), format!("$signed({b})"))
            } else {
                (a, b)
            };
            let (a, b) = if matches!(op, "/" | "%") { g.div_opnds(a, b) } else { (a, b) };
            let e = format!("({a} {op} {b})");
            if clocked {
                let init = if two { format!(" = {}", g.konst(w)) } else { String::new() };
                decl.push(format!("reg {ty} {name}{init};"));
                body.push(format!("{name} <= {e};"));
            } else {
                decl.push(format!("wire {ty} {name} = {e};"));
            }
            shown.push(name);
        }
        if clocked {
            items.push(format!("always @(posedge clk) begin {} end", body.join(" ")));
        }
    }
    let mut stim = vec!["  initial begin".to_string()];
    g.init_vars(&mut stim);
    stim.push("    #1 kick = 1;".into());
    // (unrolled: every cycle has its own values; tick: the clock edge and
    // the results)
    for _ in 0..g.rng.randint(10, 30) {
        stim.push("    #6;".into());
        for v in g.vars.clone() {
            if g.rng.random() < 0.6 {
                stim.push(format!("    {} = {};", v.name, g.stim_val(v.width())));
            }
        }
        stim.push("    tick;".into());
    }
    stim.push("    $finish;".into());
    stim.push("  end".into());
    let fmts: Vec<&str> = shown.iter().map(|_| g.int_fmt()).collect();
    items.push("task tick;".into());
    items.push("  begin".into());
    items.push("    #5 clk = 1;".into());
    items.push(format!("    #3 $display(\"P %0t {}\", $time, {});", fmts.join(" "), shown.join(", ")));
    items.push("    clk = 0;".into());
    items.push("  end".into());
    items.push("endtask".into());
    let mut src = vec!["module top;".to_string()];
    src.extend(g.decls.iter().map(|d| format!("  {d}")));
    // (functions and localparams before the nets whose drivers use them)
    src.extend(g.pre.iter().cloned());
    src.extend(decl.iter().map(|d| format!("  {d}")));
    src.extend(items.iter().map(|i| format!("  {i}")));
    src.extend(stim);
    src.push("endmodule".into());
    src.push(String::new());
    src.join("\n")
}

/// the design of `seed`: 4-state, or 2-state (never observes x or z)
pub fn gen(seed: u64, two_state: bool) -> String {
    let mut rng = Rng::new(seed.wrapping_mul(2).wrapping_add(two_state as u64));
    let k = rng.random();
    if k < 0.2 {
        return gen_nets(rng, two_state);
    }
    if k < 0.4 {
        return gen_clocked(rng, two_state);
    }
    if k < 0.55 {
        return gen_struct(rng, two_state);
    }
    if k < 0.85 {
        return gen_procs(rng, two_state);
    }
    let mut g = Gen::new(rng, two_state);
    let (nv, nr) = (g.rng.randint(4, 9), g.rng.randint(0, 3));
    g.declare(nv, nr);
    g.declare_extras();
    let n = g.rng.randint(10, 30);
    let body = g.expr_section(n);
    let mut src = vec!["module top;".to_string()];
    src.extend(g.decls.iter().map(|d| format!("  {d}")));
    src.extend(g.pre.iter().cloned());
    src.extend(body);
    src.push("endmodule".into());
    src.push(String::new());
    src.join("\n")
}
