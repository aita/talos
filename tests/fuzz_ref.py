#!/usr/bin/env python3
"""Differential fuzzing against an independent simulator: random Verilog-2005
designs (plus simple SystemVerilog that iverilog -g2012 accepts) run in
iverilog and in Talos (interpreter, --jit, and --jit --two-state for designs
that never observe x or z); the outputs must be equal.

Designs are deterministic and race-free: expression checks run in a single
process; nets change only at multiples of 10 and are sampled at offsets the
delays cannot reach; clocked processes communicate only through
nonblocking assignments.

usage: tests/fuzz_ref.py [N_SEEDS] [FIRST_SEED]   (env TALOS, KEEP, MODES)

MODES is a comma-separated subset of int,jit,two (default all). On a
mismatch the design is kept in $KEEP (default /tmp/talos-fuzz-ref) and the
first differing line is reported; output lines carry a tag (E12, N3, ...)
that names the statement that printed them.

iverilog runs with -gstrict-expr-width: by default it widens unsized
expressions so they do not lose bits, which IEEE 1364/1800 does not.

Patterns excluded on purpose (iverilog deviates from IEEE 1364/1800 there,
Talos follows the standard):
  - $itor of an operand wider than 32 bits or of an unsigned 32-bit one
    (iverilog converts it to integer first)
  - reals assigned to variables of more than 64 bits (iverilog turns -0.001
    into -2**64 in 65 bits)
  - unsized decimal literals of 2**31 or more (iverilog widens them)
  - negative exponents of a base wider than 32 bits (iverilog gives 0, not x
    or 1 as IEEE 1800-2017 table 11-4 says)
  - $rtoi of a value out of the integer range (undefined)
  - real formats of $rtoi (iverilog prints the integer as unsigned)
  - out-of-range +:/-: selects of 1-bit vectors (the direction of [n:n] is
    not defined; iverilog itself is not consistent)
  - real formats of signed integral arguments (iverilog often drops the
    sign: $display("%f", $signed(u)) shows 254.0 for u = 8'hfe)
  - 1-bit signed vectors (iverilog's %d field width of x is 1, not 2)
  - unsized signed based literals (iverilog sign-extends 'sh8 to -8)
  - signed values with x or z bits converted to real (iverilog gives
    nonsense such as -0.0)
  - constant out-of-range memory indices (iverilog folds m[9] to an
    unsized 'bx that fills the whole context)
  - $signed of a parameter (iverilog keeps it unsigned)
  - integers of more than 53 bits in real arithmetic (iverilog rounds
    them inexactly)
  - ?: of reals with an x condition (IEEE 1364-2005 5.1.13 says 0.0;
    iverilog gives the operand when both are equal)
  - part-selects of signed memory words (iverilog keeps them signed)
  - memory and bit-select indices wider than 32 bits (iverilog drops the
    high bits)
  - drivers with strength whose value is truncated to the net (iverilog
    resolves (weak1, strong0) 16'hffff on a 2-bit tri against strong 0 as
    StX); they are cast to the net width
  - rise/fall/turn-off delays of vector nets (for a new value with some x
    or z bits IEEE 1364-2005 6.1.3 says rise, iverilog takes the longest
    delay of the bits; Talos follows the LRM, tests/e2/vec_net_delay_xz.sv)
  - memories with a negative bound read with an unsigned variable index
    (iverilog wraps m[14] of m[-2:3] to m[-2])
  - $signed / $unsigned in drivers of nets with several drivers (iverilog
    resolves wor n = $unsigned(i) with a delayed driver wrongly)
  - drive strengths on nets with three drivers (a pullup or the pull of
    a tri0/tri1 net counts): iverilog combines them in order, so
    (pull1, pull0) 0 + (weak1, strong0) x + pullup gives St0..Pu0 = 0;
    combined in any order (IEEE 1364-2005 7.11) Pu0 and Pu1 make the
    result range St0..Pu1 = x, which Talos gives
  - -: selects of ascending vectors (iverilog reads v[8 -: 3] of v[8:10]
    as 000, not v[6:8] = xx0)
  - %t of integer times that $timeformat shows with fewer digits than
    they have (iverilog truncates 155ps to 0.1 ns, Talos rounds to 0.2 ns);
    $timeformat uses ps or fs
  - ?: with an unknown condition and z in the same bit of both operands
    (iverilog gives z, IEEE 1364-2005 table 5-21 says x): drivers of tri-
    state nets use known conditions
  - case with a signed selector and unsigned items (see case_stmt)
  - zero delays in delay specifications (#0, #(2, 0)): whether a net
    glitches within a time step depends on the evaluation order
  - X for an all-x top digit of %h/%o (see same_line)
"""
import os, random, subprocess, sys

TALOS = os.environ.get("TALOS", "./target/release/talos")
KEEP = os.environ.get("KEEP", "/tmp/talos-fuzz-ref")
MODES = os.environ.get("MODES", "int,jit,two").split(",")


class Gen:
    def __init__(self, rng, two_state):
        self.rng = rng
        self.two = two_state
        self.decls = []
        self.vars = []   # (name, msb, lsb, signed)
        self.reals = []
        self.mems = []   # (name, width, lo, hi, signed)
        self.funcs = []  # callables: f(gen, d) -> call text
        self.tasks = []  # (name, arg widths)
        self.pre = []    # module items before the processes
        self.casts = True  # $signed / $unsigned allowed
        self.ntag = 0

    def tag(self, p="E"):
        self.ntag += 1
        return f"{p}{self.ntag}"

    # ------------------------------------------------------------ constants
    def bits(self, w):
        r = self.rng
        if self.two or r.random() < 0.7:
            return "".join(r.choice("01") for _ in range(w))
        return "".join(r.choice("01xz" if r.random() < 0.5 else "0011x") for _ in range(w))

    def const(self, w=None, sized=True):
        r = self.rng
        if w is None:
            w = r.choice([1, 2, 3, 4, 5, 7, 8, 12, 16, 31, 32, 33, 40, 63, 64, 65, 70, 128])
        k = r.random()
        s = "s" if r.random() < 0.3 else ""
        if not sized and k < 0.4:
            v = r.choice([0, 1, 2, 3, 5, 7, 8, 15, 16, 31, 32, 63, 100, 255, 1000, 2**31 - 1, r.getrandbits(31)])
            if r.random() < 0.3:
                return f"(-({v}))"
            if r.random() < 0.2:
                return f"'{s}d{v % (1 << 26)}"
            if r.random() < 0.2:
                return f"'h{v:x}"
            return f"{v}"
        if not sized and k < 0.45 and not self.two:
            return r.choice(["'bx", "'bz", "'hx", "'b1x", "'b0z"])
        if k < 0.75:
            b = self.bits(w)
            if r.random() < 0.3 and w > 4:
                b = b[: r.randint(1, w)]   # fewer digits than the size
            return f"{w}'{s}b{b}"
        v = r.getrandbits(w)
        if r.random() < 0.2:
            v = r.choice([0, 1, (1 << w) - 1, 1 << (w - 1), (1 << (w - 1)) - 1])
        if r.random() < 0.15 and not self.two and w >= 4:
            hx = f"{v:x}"
            i = r.randrange(len(hx))
            hx = hx[:i] + r.choice("xz") + hx[i + 1:]
            return f"{w}'{s}h{hx}"
        if r.random() < 0.5:
            return f"{w}'{s}h{v:x}"
        if r.random() < 0.5:
            return f"{w}'{s}o{v:o}"
        return f"{w}'{s}d{v}"

    def real_const(self):
        r = self.rng
        return r.choice(["0.0", "1.0", "-1.0", "0.5", "-0.5", "1.5", "2.5", "-2.5", "3.25", "-7.75",
                         "1e3", "1.5e-3", "123456.789", "-0.001", "1e10", "2.0", "0.1", "9.999",
                         f"{r.uniform(-1000, 1000):.4f}", f"{r.uniform(-10, 10):.2f}"])

    # ------------------------------------------------------------ declarations
    def declare_extras(self):
        """memories, functions and tasks"""
        r = self.rng
        for i in range(r.randint(0, 2)):
            w = r.choice([1, 4, 8, 12, 33, 70])
            lo = r.choice([0, 0, 1, 3])
            hi = lo + r.randint(1, 7)
            sg = r.random() < 0.3 and w > 1
            name = f"m{i}"
            rg = f"[{hi}:{lo}]" if r.random() < 0.3 else f"[{lo}:{hi}]"
            self.decls.append(f"reg{' signed' if sg else ''} [{w - 1}:0] {name} {rg};")
            self.mems.append((name, w, lo, hi, sg))
        ops = ["+", "-", "^", "|", "&", "*"]
        if r.random() < 0.6:
            w = r.choice([4, 8, 13, 40, 64, 70])
            o1, o2 = r.choice(ops), r.choice(ops)
            c = r.randint(0, 9)
            sh = r.choice([">>", ">>>", "<<"])
            self.pre.append(f"""  function automatic [{w}:0] fr(input [{w - 1}:0] x, input integer n);
    if (n <= 0) fr = x;
    else fr = fr(x {o1} (x {sh} 1), n - 1) {o2} {c};
  endfunction""")
            self.funcs.append(lambda d: f"fr({self.expr(d + 1)}, {self.rng.randint(-1, 5)})")
        if r.random() < 0.4:
            self.pre.append("""  function automatic integer fib(input integer n);
    if (n < 2) fib = n;
    else fib = fib(n - 1) + fib(n - 2);
  endfunction""")
            self.funcs.append(lambda d: f"fib({self.rng.randint(0, 12)})")
        if r.random() < 0.5:
            sh = r.choice([">>>", ">>", "<<<", "+", "-", "*", "/"]) if not self.two else r.choice([">>>", ">>", "<<<", "+", "-", "*"])
            aw = r.choice([4, 8, 16, 33])
            self.pre.append(f"""  function signed [{aw - 1}:0] fs(input signed [{aw - 1}:0] a, input [3:0] b);
    fs = a {sh} b;
  endfunction""")
            self.funcs.append(lambda d: f"fs({self.expr(d + 1)}, {self.expr(d + 1)})")
        if r.random() < 0.4:
            aw = r.choice([8, 16, 20])
            cond = r.choice(["a[i]", "a[i] === 1'b1", "a[i] !== 1'b0", "!a[i]"]) if not self.two else r.choice(["a[i]", "!a[i]"])
            self.pre.append(f"""  function [15:0] fl(input [{aw - 1}:0] a);
    integer i;
    begin
      fl = 0;
      for (i = 0; i < {aw}; i = i + 1)
        if ({cond}) fl = fl + i;
    end
  endfunction""")
            self.funcs.append(lambda d: f"fl({self.expr(d + 1)})")
        if r.random() < 0.4:
            k = r.randint(1, 300)
            self.pre.append(f"""  function integer clog2f(input integer v);
    integer t;
    begin
      clog2f = 0;
      for (t = v - 1; t > 0; t = t >> 1) clog2f = clog2f + 1;
    end
  endfunction
  localparam LP = clog2f({k}) + {r.randint(0, 3)};
  localparam [LP:0] LQ = {{(LP + 1){{1'b1}}}};""")
            self.funcs.append(lambda d: self.rng.choice(["LP", "{LQ}", "(LQ ^ LP)"]))
        if r.random() < 0.5:
            aw = r.choice([3, 8, 12])
            op = r.choice(["+", "^", "*", "-"])
            self.pre.append(f"""  task automatic tk(input [{aw - 1}:0] a, inout [7:0] c, output [{aw + 7}:0] b);
    begin
      b = {{a, c}} {op} {r.randint(0, 99)};
      c = c + 1;
    end
  endtask""")
            self.tasks.append("tk")

    def declare(self, nvars, nreals):
        r = self.rng
        for i in range(nvars):
            kind = r.random()
            name = f"v{i}"
            if kind < 0.12:
                self.decls.append(f"integer {name};")
                self.vars.append((name, 31, 0, True))
                continue
            if kind < 0.16:
                self.decls.append(f"time {name};")
                self.vars.append((name, 63, 0, False))
                continue
            w = r.choice([1, 2, 3, 4, 5, 7, 8, 9, 12, 16, 17, 31, 32, 33, 48, 63, 64, 65, 80, 100, 128])
            lsb = r.choice([0, 0, 0, 0, 1, 3, 4, 8]) if r.random() < 0.8 else -r.randint(1, 4)
            asc = r.random() < 0.15
            signed = r.random() < 0.4 and w > 1
            msb = lsb + w - 1
            rng_txt = f"[{lsb}:{msb}]" if asc else f"[{msb}:{lsb}]"
            sg = " signed" if signed else ""
            self.decls.append(f"reg{sg} {rng_txt} {name};")
            self.vars.append((name, (lsb if asc else msb), (msb if asc else lsb), signed))
        for i in range(nreals):
            self.decls.append(f"real r{i};")
            self.reals.append(f"r{i}")

    def uvars(self):
        """variables a real expression may read: iverilog converts signed
        values with x or z bits to real wrongly"""
        u = [v for v in self.vars if (not v[3] or self.two) and self.width(v) <= 53]
        return u or [("1'b1", 0, 0, False)]

    def width(self, v):
        return abs(v[1] - v[2]) + 1

    # ------------------------------------------------------------ expressions
    def index_expr(self, v):
        """An index into v: in range, at the edges, out of range, or x."""
        r = self.rng
        lo, hi = min(v[1], v[2]), max(v[1], v[2])
        k = r.random()
        if k < 0.6:
            return str(r.randint(lo, hi))
        if k < 0.75 and not self.two:
            return str(r.choice([lo - 1, hi + 1, hi + 5, lo - 3]))
        if k < 0.9:
            u = r.choice(self.vars)
            if self.two:
                # keep it in range: (u % width) + lo is still unsigned-safe
                return f"(({u[0]} & 7) + {lo})" if hi - lo >= 7 and lo >= 0 else str(r.randint(lo, hi))
            if self.width(u) <= 8:
                return u[0]
            # a 4-bit slice: iverilog drops the high bits of an index wider
            # than 32 bits instead of giving x
            b = min(u[1], u[2])
            return f"{u[0]}[{b + 3}:{b}]" if u[1] > u[2] else f"{u[0]}[{b}:{b + 3}]"
        if self.two:
            return str(r.randint(lo, hi))
        return r.choice(["1'bx", "4'bz", "'bx"])

    def mem_index(self, m):
        r = self.rng
        k = r.random()
        if self.two or k < 0.7:
            return str(r.randint(m[2], m[3]))
        return r.choice([v for v in self.vars if self.width(v) <= 32] or [("0",)])[0]

    def primary(self, d, sized=False):
        r = self.rng
        k = r.random()
        if self.mems and k < 0.1:
            m = r.choice(self.mems)
            if r.random() < 0.3 and m[1] > 2 and not m[4]:
                b = r.randint(0, m[1] - 2)
                return f"{m[0]}[{self.mem_index(m)}][{b + 1}:{b}]"
            return f"{m[0]}[{self.mem_index(m)}]"
        if self.funcs and k < 0.16:
            return r.choice(self.funcs)(d)
        k = r.random()
        if k < 0.45:
            return r.choice(self.vars)[0]
        if k < 0.7:
            return self.const(sized=sized)
        v = r.choice(self.vars)
        w = self.width(v)
        k2 = r.random()
        if k2 < 0.35:
            return f"{v[0]}[{self.index_expr(v)}]"
        if k2 < 0.65 and w > 1:
            lo, hi = min(v[1], v[2]), max(v[1], v[2])
            a, b = sorted([r.randint(lo, hi), r.randint(lo, hi)])
            if not self.two and r.random() < 0.1:
                b = hi + r.randint(1, 3)
            if v[1] >= v[2]:
                return f"{v[0]}[{b}:{a}]"
            return f"{v[0]}[{a}:{b}]"
        if w == 1:
            return v[0]
        kw = r.randint(1, min(w + 2, 12))
        op = r.choice(["+:", "-:"]) if v[1] >= v[2] else "+:"
        if self.two:
            lo, hi = min(v[1], v[2]), max(v[1], v[2])
            kw = r.randint(1, w)
            base = r.randint(lo, hi - kw + 1)
            if op == "-:":
                base += kw - 1
            return f"{v[0]}[{base} {op} {kw}]"
        return f"{v[0]}[{self.index_expr(v)} {op} {kw}]"

    def expr(self, d=0, sized=False):
        r = self.rng
        if d > 3 or r.random() < 0.25 + 0.15 * d:
            return self.primary(d, sized)
        k = r.randint(0, 24)
        a = lambda s=sized: self.expr(d + 1, s)
        if k <= 6:
            ops = ["+", "-", "*", "&", "|", "^", "~^", "^~", "==", "!=", "===", "!==", "<", "<=", ">", ">=",
                   "&&", "||", "<<", ">>", "<<<", ">>>", "/", "%"]
            if self.two:
                ops = [o for o in ops if o not in ("/", "%")]
            op = r.choice(ops)
            rhs = a()
            if op in ("<<", ">>", "<<<", ">>>") and r.random() < 0.7:
                rhs = r.choice([str(r.randint(0, 9)), self.const(r.choice([3, 4, 5, 7])), str(r.randint(0, 70))])
            if self.two and op in ("<<", ">>", "<<<", ">>>"):
                rhs = str(r.randint(0, 70))
            if sized and rhs[0].isdigit() and "'" not in rhs:
                rhs = "7'd" + rhs
            return f"({a()} {op} {rhs})"
        if k == 7:
            op = r.choice(["/", "%"])
            if self.two:
                return "(" + a() + f" {op} " + r.choice(["4'sd3", "8'd200", "3'd2"] + ([] if sized else ['3', '7', '-5', '2'])) + ")"
            return "(" + a() + f" {op} " + r.choice([a(), "1'b0", "4'sd7", "3'b101"] + ([] if sized else ['0', '-1', '3', '7', '-5'])) + ")"
        if k == 8:
            base = a()
            e = r.choice(["0", "1", "2", "3", "5", "4'd3", "2'b11", f"$unsigned({self.primary(d, sized)})"])
            if self.two:
                e = r.choice(["2'd0", "2'd1", "2'd2", "3'd3", "3'd5"])
            elif sized and e[0] in "0123456789-":
                e = "4'd3" if e[0] != "-" else "3'sb111"
            return f"({base} ** {e})"
        if k == 9:
            return f"({r.choice(['-', '~', '!', '&', '|', '^', '~&', '~|', '~^', '+'])} {a()})"
        if k == 10:
            return f"({a()} ? {a()} : {a()})"
        if k == 11:
            n = r.randint(2, 3)
            return "{" + ", ".join(self.expr(d + 1, True) for _ in range(n)) + "}"
        if k == 12:
            return "{" + str(r.randint(1, 4)) + "{" + self.expr(d + 1, True) + "}}"
        if k == 13 and self.casts:
            return f"$signed({a()})"
        if k == 14 and self.casts:
            return f"$unsigned({a()})"
        if k == 15:
            return f"$rtoi({self.small_rexpr()})"
        if k == 16 and self.reals:
            return f"({self.rexpr(d + 1)} {r.choice(['<', '>', '==', '!=', '>=', '<='])} {self.rexpr(d + 1)})"
        if k == 17:
            return f"({a()} {r.choice(['<<<', '>>>'])} 6'd{r.randint(0, 40)})"
        if k == 18:
            v = r.choice(self.vars)
            return f"{v[0]}[{self.index_expr(v)}]"
        if k == 19 and self.reals:
            return f"(({self.rexpr(d + 1)}) && {a()})"
        return f"({a()} {r.choice(['+', '-', '^', '&'])} {a()})"

    def small_rexpr(self, d=0):
        """a real expression whose value fits an integer"""
        r = self.rng
        if d > 2 or r.random() < 0.4:
            # unsigned: iverilog's $rtoi(i) of a signed i treats i as unsigned
            v = r.choice([u for u in self.uvars() if not u[3]] or [("1'b1", 0, 0, False)])
            if r.random() < 0.3 and self.width(v) <= 16:
                return f"{v[0]}" if self.two else f"{v[0]}"
            return r.choice(["0.0", "1.5", "-2.5", "0.49", "-0.5", "3.75", "999.999", "-1000.5", "7.0"])
        return f"({self.small_rexpr(d + 1)} {r.choice(['+', '-', '/ 2.0 +'])} {self.small_rexpr(d + 1)})"

    def rexpr(self, d=0):
        r = self.rng
        if d > 3 or r.random() < 0.3 + 0.15 * d:
            k = r.random()
            if k < 0.5:
                return r.choice(self.reals)
            if k < 0.8:
                return self.real_const()
            v = r.choice(self.uvars())
            if (self.width(v) <= 31 or v[3] and self.width(v) == 32) and (self.two or r.random() < 0.5):
                return f"$itor({v[0]})"
            return v[0]
        k = r.randint(0, 6)
        if k <= 2:
            return f"({self.rexpr(d + 1)} {r.choice(['+', '-', '*'])} {self.rexpr(d + 1)})"
        if k == 3:
            return f"({self.rexpr(d + 1)} / {r.choice(['2.0', '3.0', '-4.0', '0.25', '7'])})"
        if k == 4:
            return f"(-({self.rexpr(d + 1)}))"
        if k == 5:
            c = self.expr(d + 1)
            if not self.two:
                c = f"(({c}) === 1'b1)"
            return f"({c} ? {self.rexpr(d + 1)} : {self.rexpr(d + 1)})"
        e = self.expr(d + 2)
        return f"({self.rexpr(d + 1)} + ({e if self.two else '$unsigned(' + e + ')'} % 1000000))"

    # ------------------------------------------------------------ formats
    def int_fmt(self):
        r = self.rng
        return r.choice(["%b", "%o", "%d", "%h", "%x", "%0d", "%0b", "%0h", "%5d", "%0o", "%3d", "%12d",
                         "%d", "%h", "%b", "%D", "%H", "%B", "%O", "%10h", "%1d", "%0x"])

    def real_fmt(self):
        r = self.rng
        return r.choice(["%f", "%e", "%g", "%0.3f", "%10.4f", "%.2e", "%12.3g", "%0f", "%-8.2f|", "%f"])

    # ------------------------------------------------------------ sections
    def init_vars(self, lines):
        r = self.rng
        for v in self.vars:
            if self.two or r.random() < 0.9:
                lines.append(f"    {v[0]} = {self.const(self.width(v))};")
        for x in self.reals:
            lines.append(f"    {x} = {self.real_const()};")
        for m in self.mems:
            for i in range(m[2], m[3] + 1):
                if self.two or r.random() < 0.8:
                    lines.append(f"    {m[0]}[{i}] = {self.const(m[1])};")

    def expr_section(self, n):
        r = self.rng
        lines = ["  initial begin"]
        self.init_vars(lines)
        for _ in range(n):
            k = r.random()
            t = self.tag()
            if k < 0.4:
                e = self.expr()
                lines.append(f'    $display("{t} {self.int_fmt()}", {e});')
            elif k < 0.7:
                tv = r.choice(self.vars)
                lines.append(f"    {tv[0]} = {self.expr()};")
                lines.append(f'    $display("{t} {self.int_fmt()} %b", {tv[0]}, {tv[0]});')
            elif k < 0.78 and self.reals:
                rv = r.choice(self.reals)
                lines.append(f"    {rv} = {self.rexpr()};")
                lines.append(f'    $display("{t} {self.real_fmt()}", {rv});')
            elif k < 0.84 and self.reals:
                tv = r.choice([v for v in self.vars if self.width(v) <= 64] or self.vars)
                lines.append(f"    {tv[0]} = {self.rexpr()};")
                lines.append(f'    $display("{t} %b", {tv[0]});')
            elif k < 0.9:
                # a real format of an integer expression and vice versa
                e = self.expr()
                while "$rtoi" in e or e.startswith("$signed("):
                    e = self.expr()
                lines.append(f'    $display("{t} {r.choice(["%e", "%f", "%g", "%0.2f"])}", $unsigned({e}));')
            elif k < 0.93:
                lines.append(self.case_stmt(t))
            elif k < 0.96 and self.mems:
                m = r.choice(self.mems)
                lines.append(f"    {m[0]}[{self.mem_index(m)}] = {self.expr()};")
                i = r.randint(m[2], m[3])
                lines.append(f'    $display("{t} %b %b", {m[0]}[{i}], {m[0]}[{r.randint(m[2], m[3])}]);')
            elif k < 0.98 and self.tasks:
                a, b = r.choice(self.vars), r.choice(self.vars)
                while b == a:
                    b = r.choice(self.vars)
                lines.append(f"    tk({self.expr()}, {a[0]}, {b[0]});")
                lines.append(f'    $display("{t} %h %h", {a[0]}, {b[0]});')
            else:
                tv = r.choice(self.vars)
                e = self.expr()
                op = r.choice(["+", "-", "*", "&", "|", "^", "<<", ">>", ">>>"])
                lines.append(f"    {tv[0]} = {tv[0]} {op} {e};")
                lines.append(f'    $display("{t} %h", {tv[0]});')
        lines.append("  end")
        return lines

    def case_stmt(self, t):
        r = self.rng
        kw = r.choice(["case", "casez", "casex"]) if not self.two else r.choice(["case", "casez"])
        sel = self.expr()
        w = r.choice([2, 3, 4, 5, 8])
        items = []
        used = set()
        for i in range(r.randint(1, 4)):
            if kw == "case" and self.two:
                pat = "".join(r.choice("01") for _ in range(w))
            elif self.two:
                pat = "".join(r.choice("01?") for _ in range(w))
            else:
                pat = "".join(r.choice("01xz?" if kw != "case" else "01xz") for _ in range(w))
            if pat in used:
                continue
            used.add(pat)
            items.append(f"      {w}'b{pat}: $display(\"{t} item{i}\");")
        if r.random() < 0.6:
            items.append(f'      default: $display("{t} default");')
        # $unsigned: iverilog matches a signed selector against several
        # unsigned items wrongly (case (s) with s = 3'sb111 misses 5'b00111)
        # iverilog also mismatches $unsigned($signed(x)) of a 1-bit x against
        # wider items (casez ($unsigned($signed(1'b1))) matches 8'b0?111?1?);
        # a concatenation makes that operand unsigned instead
        if sel.startswith("$signed("):
            sel = "{" + sel + "}"
        return f"    {kw} ($unsigned({sel}))\n" + "\n".join(items) + "\n    endcase"


def gen_nets(rng, two):
    """Continuous assignments and gates with delays, nets with several
    drivers and strengths. Inputs change every 10 time units; all paths are
    shorter than 9, so values sampled at 10k+9 are settled."""
    g = Gen(rng, two)
    ni = rng.randint(2, 5)
    decl, items = [], []
    sig = []      # (name, msb, lsb, signed, arrival)
    for i in range(ni):
        w = rng.choice([1, 2, 3, 4, 5, 8, 12, 16, 33])
        sg = rng.random() < 0.3 and w > 1
        decl.append(f"reg{' signed' if sg else ''} [{w - 1}:0] i{i};")
        sig.append((f"i{i}", w - 1, 0, sg, 0))
    outs = []

    def delay(maxd, three=False, vec=False):
        k = rng.random()
        if k < 0.3 or maxd <= 0:
            return "", 0
        if k < 0.6 or vec:
            d = rng.randint(1, maxd)
            return f"#{d} ", d
        if k < 0.85 or not three:
            a, b = rng.randint(1, maxd), rng.randint(1, maxd)
            return f"#({a}, {b}) ", max(a, b)
        a, b, c = rng.randint(1, maxd), rng.randint(1, maxd), rng.randint(1, maxd)
        return f"#({a}, {b}, {c}) ", max(a, b, c)

    def readable(limit):
        return [x for x in sig if x[4] <= limit]

    nn = rng.randint(3, 9)
    for j in range(nn):
        k = rng.random()
        name = f"n{j}"
        if k < 0.4:
            # continuous assignment of an expression
            w = rng.choice([1, 2, 4, 7, 8, 16, 32, 40])
            sg = rng.random() < 0.3 and w > 1
            dl, d = delay(3, True, w > 1)
            src = readable(8 - d)
            g.vars = [x[:4] for x in src]
            e = g.expr(1)
            arr = d + max(x[4] for x in src)
            if rng.random() < 0.5:
                decl.append(f"wire{' signed' if sg else ''} [{w - 1}:0] {name};")
                items.append(f"assign {dl}{name} = {e};")
            else:
                decl.append(f"wire{' signed' if sg else ''} [{w - 1}:0] {dl}{name} = {e};")
            sig.append((name, w - 1, 0, sg, arr))
            outs.append(name)
        elif k < 0.7:
            # a gate primitive
            src = readable(6)
            def bit():
                x = rng.choice(src)
                return f"{x[0]}[{rng.randint(x[2], x[1])}]" if x[1] > x[2] else x[0]
            gt = rng.choice(["and", "or", "nand", "nor", "xor", "xnor", "buf", "not", "bufif0", "bufif1", "notif0", "notif1"])
            if two and gt.startswith(("bufif", "notif")):
                gt = "xor"
            dl, d = delay(2, gt.startswith(("bufif", "notif")))
            arr = d + max(x[4] for x in src)
            if gt in ("buf", "not"):
                n2 = f"{name}b"
                decl.append(f"wire [0:0] {name}, {n2};")
                items.append(f"{gt} {dl}g{j} ({name}, {n2}, {bit()});")
                sig.append((n2, 0, 0, False, arr))
                outs.append(n2)
            elif gt.startswith(("bufif", "notif")):
                decl.append(f"wire [0:0] {name};")
                items.append(f"{gt} {dl}g{j} ({name}, {bit()}, {bit()});")
            else:
                ins = ", ".join(bit() for _ in range(rng.randint(2, 4)))
                decl.append(f"wire [0:0] {name};")
                items.append(f"{gt} {dl}g{j} ({name}, {ins});")
            sig.append((name, 0, 0, False, arr))
            outs.append(name)
        else:
            # a net with several drivers
            w = rng.choice([1, 2, 4, 8])
            if two:
                kind = rng.choice(["wand", "wor", "triand", "trior"])
            else:
                kind = rng.choice(["wire", "tri", "wand", "wor", "tri0", "tri1", "triand", "trior", "wire", "tri"])
            decl.append(f"{kind} [{w - 1}:0] {name};")
            src = readable(5)
            g.vars = [x[:4] for x in src]
            # iverilog resolves wor n = $unsigned(a) with another delayed
            # driver wrongly
            g.casts = False
            arr = 0
            nd = rng.randint(2, 3)
            # highz strengths only with two drivers and no pull of the net
            # type: iverilog resolves SuL + Pu0 + Pu1 to 0, not x
            hz = nd == 2 and kind in ("wire", "tri")
            any_st = False
            for q in range(nd):
                st = ""
                # no strengths on tri0/tri1: their pull is a third driver
                if not two and kind in ("wire", "tri") and nd == 2 and rng.random() < 0.6:
                    s1 = rng.choice(["supply1", "strong1", "pull1", "weak1"] + (["highz1"] if hz else []))
                    s0 = rng.choice(["supply0", "strong0", "pull0", "weak0"] + ([] if s1 == "highz1" or not hz else ["highz0"]))
                    st = f"({s1}, {s0}) "
                    any_st = True
                dl, d = delay(2, True, w > 1)
                e = g.expr(1)
                if not two and rng.random() < 0.6:
                    c = rng.choice(src)
                    cb = f"{c[0]}[{rng.randint(c[2], c[1])}]" if c[1] > c[2] else c[0]
                    # a known condition: iverilog merges z and z of an
                    # unknown condition to z, IEEE 1364-2005 table 5-21 says x
                    e = f"({cb} === 1'b1) ? {e} : {w}'b{''.join(rng.choice('zzz01x') for _ in range(w))}"
                if st:
                    e = f"{w}'({e})"
                items.append(f"assign {st}{dl}{name} = {e};")
                arr = max(arr, d + max(x[4] for x in src))
            # a pullup/pulldown is a third driver: none with strengths
            if not two and not any_st and kind in ("wire", "tri") and rng.random() < 0.3:
                items.append(f"{rng.choice(['pullup', 'pulldown'])} (pu{j}) ;".replace(f"(pu{j})", f"({name}[0])"))
            g.casts = True
            sig.append((name, w - 1, 0, False, arr))
            outs.append(name)
    stim = ["  initial begin"]
    for x in sig[:ni]:
        stim.append(f"    {x[0]} = {g.const(x[1] + 1)};")
    for step in range(rng.randint(4, 10)):
        stim.append("    #10;")
        for x in sig[:ni]:
            if rng.random() < 0.6:
                stim.append(f"    {x[0]} = {g.const(x[1] + 1)};")
    stim.append("    #10 $finish;")
    stim.append("  end")
    fmt = " ".join("%b" for _ in outs)
    samp = ["  initial begin", "    #19;", "    forever begin",
            f'      $display("N %0t {fmt}", $time, {", ".join(outs)});', "      #10;", "    end", "  end"]
    mon = []
    if not two:
        ms = rng.sample(outs, min(len(outs), rng.randint(1, 3)))
        # from time 10: before the first updates of delayed drivers, the
        # nets of iverilog show their drivers' inputs, not x (IEEE
        # 1364-2005 4.6: drivers start at x)
        mon = [f'  initial #10 $monitor("M %0t {" ".join("%b" for _ in ms)}", $time, {", ".join(ms)});']
    src = ["module top;"] + ["  " + d for d in decl] + ["  " + i for i in items] + stim + samp + mon + ["endmodule", ""]
    return "\n".join(src)


def gen_clocked(rng, two):
    """Clocked processes that communicate through nonblocking assignments,
    some with intra-assignment delays; inputs change between clock edges."""
    g = Gen(rng, two)
    decl, items = ["reg clk = 0;", "always #5 clk = ~clk;"], []
    ni, nq = rng.randint(1, 3), rng.randint(2, 6)
    sig = []
    for i in range(ni):
        w = rng.choice([1, 3, 4, 8, 16, 33])
        sg = rng.random() < 0.3 and w > 1
        decl.append(f"reg{' signed' if sg else ''} [{w - 1}:0] i{i};")
        sig.append((f"i{i}", w - 1, 0, sg))
    qs = []
    for i in range(nq):
        w = rng.choice([1, 2, 4, 8, 12, 32, 64, 65])
        sg = rng.random() < 0.3 and w > 1
        init = f" = {g.const(w)}" if two or rng.random() < 0.7 else ""
        decl.append(f"reg{' signed' if sg else ''} [{w - 1}:0] q{i}{init};")
        qs.append((f"q{i}", w - 1, 0, sg))
    mem = rng.random() < 0.4
    if mem:
        decl.append(f"reg [7:0] mem [0:{2 * nq - 1}];")
        decl.append("integer k;")
        items.append(f"initial for (k = 0; k < {2 * nq}; k = k + 1) mem[k] = k * 37;")
    g.vars = sig + qs
    # combinational processes: read inputs and clocked variables, written
    # only here, read by the clocked processes at the next edge; `kick`
    # wakes them all at time 1, after the races of time 0
    decl.append("reg kick = 0;")
    items.append("initial #1 kick = 1;")
    for c in range(rng.randint(0, 3)):
        w = rng.choice([1, 4, 8, 16, 33])
        name = f"c{c}"
        decl.append(f"reg [{w - 1}:0] {name};")
        body = []
        k = rng.random()
        if k < 0.3:
            body.append(f"{name} = {g.expr(1)};")
        elif k < 0.55:
            body.append(f"if ({g.expr(2)}) {name} = {g.expr(1)};")
            body.append(f"else {name} = {g.expr(1)};")
        elif k < 0.8:
            decl.append(f"integer j{c};")
            body.append(f"{name} = {g.const(w)};")
            body.append(f"for (j{c} = 0; j{c} < {rng.randint(1, 8)}; j{c} = j{c} + 1)")
            body.append(f"  {name} = ({name} {rng.choice(['+', '^', '<<', '-'])} {g.expr(2)}) {rng.choice(['^', '+', '|'])} j{c};")
        else:
            body.append(f"casez ({g.expr(2)} & 7)")
            body.append(f"  3'b0?1: {name} = {g.expr(1)};")
            body.append(f"  3'b1?0, 3'b010: {name} = {g.expr(1)};")
            body.append(f"  default: {name} = {g.expr(1)};")
            body.append("endcase")
        decl.append(f"reg kd{c};")
        items.append("always @* begin")
        items.append(f"  kd{c} = kick;")
        items += ["  " + l for l in body]
        items.append("end")
        g.vars = g.vars + [(name, w - 1, 0, False)]
    rst = rng.random() < 0.4
    if rst:
        decl.append("reg rst_n;")
    for i, q in enumerate(qs):
        lines = []
        dl = rng.choice(["", "", "#1 ", "#2 ", "#3 "])
        k = rng.random()
        if k < 0.4:
            lines.append(f"{q[0]} <= {dl}{g.expr(1)};")
        elif k < 0.7:
            lines.append(f"if ({g.expr(2)}) {q[0]} <= {dl}{g.expr(1)};")
            lines.append(f"else {q[0]} <= {g.expr(1)};")
        elif k < 0.85:
            lines.append(f"case ({g.expr(2)} & 3)")
            for c in range(3):
                lines.append(f"  {c}: {q[0]} <= {dl}{g.expr(1)};")
            lines.append(f"  default: {q[0]} <= {q[0]} + 1;")
            lines.append("endcase")
        else:
            # a blocking temporary feeding the nonblocking assignment
            lines.append(f"t{i} = {g.expr(1)};")
            lines.append(f"{q[0]} <= {dl}t{i} ^ {g.expr(1)};")
            decl.append(f"reg [15:0] t{i};")
        if mem and rng.random() < 0.4:
            # each process writes its own words: no write-write races
            lines.append(f"mem[({q[0]} & 1) + {2 * i}] <= {g.expr(1)};")
            lines.append(f"{q[0]} <= mem[$unsigned({g.expr(2)}) % {2 * nq}];")
        sens = "posedge clk"
        if rst and rng.random() < 0.6:
            sens += " or negedge rst_n"
            lines = [f"if (!rst_n) {q[0]} <= {g.const(q[1] + 1)};", "else begin"] + ["  " + l for l in lines] + ["end"]
        items.append(f"always @({sens}) begin")
        items += ["  " + l for l in lines]
        items.append("end")
    stim = ["  initial begin"]
    if rst:
        stim.append("    rst_n = 1;")
    for x in sig:
        stim.append(f"    {x[0]} = {g.const(x[1] + 1)};")
    stim.append("    #2;")
    for step in range(rng.randint(5, 12)):
        for x in sig:
            if rng.random() < 0.6:
                stim.append(f"    {x[0]} = {g.const(x[1] + 1)};")
        if rst and rng.random() < 0.2:
            stim.append(f"    rst_n = {rng.choice([0, 1, 1])};")
        stim.append("    #10;")
    stim.append("    $finish;")
    stim.append("  end")
    names = [q[0] for q in qs]
    fmts = [rng.choice(["%h", "%b", "%d", "%0d", "%o"]) for _ in names]
    samp = [f'  always @(negedge clk) $display("C %0t {" ".join(fmts)}", $time, {", ".join(names)});']
    if rng.random() < 0.5:
        samp.append(f'  always @(posedge clk) $strobe("S %0t %h", $time, {rng.choice(names)});')
    src = ["module top;"] + ["  " + d for d in decl] + ["  " + i for i in items] + stim + samp + ["endmodule", ""]
    return "\n".join(src)


def gen_struct(rng, two):
    """Parameters with overrides (ordered, named, defparam), localparams from
    constant functions, generate loops and if/case, hierarchical reads,
    timescales with %t / $timeformat, $display formats of strings and
    characters."""
    g = Gen(rng, two)
    W = rng.choice([3, 4, 5, 8, 12])
    K = rng.randint(0, 9)
    ops = ["^", "&", "|", "+", "-"]
    o1, o2, o3 = rng.choice(ops), rng.choice(ops), rng.choice(ops)
    unit = rng.choice(["1ns/1ps", "10ns/1ns", "1us/10ns", "1ps/1ps", "100ps/10ps"])
    sub = f"""`timescale {unit}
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
"""
    insts = []
    decl = []
    n = rng.randint(2, 4)
    for j in range(n):
        w = rng.choice([2, 3, 4, 5, 7, 9])
        k = rng.randint(0, 12)
        sv = rng.randint(-100, 100)
        rv = rng.choice(["0.5", "2.25", "-1.75", "3.0"])
        style = rng.random()
        if style < 0.3:
            ov = f"#({w}, {k})"
        elif style < 0.6:
            ov = f"#(.W({w}), .S({sv}), .R({rv}))"
        elif style < 0.8:
            ov = ""
            w = 4
            k = 3
        else:
            ov = ""
            decl.append(f"defparam u{j}.W = {w};")
            decl.append(f"defparam u{j}.K = {k};")
        decl.append(f"reg [{w - 1}:0] a{j}, b{j};")
        decl.append(f"wire [{w - 1}:0] y{j};")
        decl.append(f"wire [{w}:0] z{j};")
        decl.append(f"wire [7:0] c{j};")
        insts.append(f"sub {ov} u{j} (.a(a{j}), .b(b{j}), .y(y{j}), .z(z{j}), .c(c{j}));")
    tunit = rng.choice(["1ns/1ps", "1ns/100ps", "10ps/1ps", "1us/1ns"])
    stim = ["  initial begin"]
    if rng.random() < 0.5:
        stim.append(f"    $timeformat({rng.choice([-12, -15])}, {rng.randint(0, 3)}, \" {rng.choice(['ns', 'ps', 'u', ''])}\", {rng.randint(0, 15)});")
    for step in range(rng.randint(2, 5)):
        for j in range(n):
            stim.append(f"    a{j} = {g.const(9)}; b{j} = {g.const(9)};")
        d = rng.choice(["1", "2.5", "0.75", "10", "3.333"])
        stim.append(f"    #{d};")
        for j in range(n):
            stim.append(f'    $display("S %t %0t %d %b %h %0d %0d %0d %0d", $time, $realtime, {j}, y{j}, z{j}, c{j}, u{j}.L, u{j}.M, u{j}.RI);')
        k = rng.random()
        if k < 0.4:
            stim.append(f'    $display("P %c%c %s|%5s|%-6s|%0s", 8\'d{rng.randint(65, 90)}, 7\'d{rng.randint(97, 122)}, "ab", "c", "de", "");')
        elif k < 0.7:
            stim.append(f'    $display("Q %t %10t %-10t|%f %e", {rng.choice(["1.5", "10", "$time", "$realtime", "2"])}, $time, $time, $realtime, $realtime);')
        else:
            stim.append(f'    $display("R %0d %0d %d %d", $bits(y0), $bits(z{n - 1}), u0.W, u{n - 1}.K);')
    stim.append("    $finish;")
    stim.append("  end")
    src = [sub, f"`timescale {tunit}", "module top;"] + ["  " + d for d in decl] + ["  " + i for i in insts] + stim + ["endmodule", ""]
    return "\n".join(src)


def gen(rng, two_state):
    k = rng.random()
    if k < 0.2:
        return gen_nets(rng, two_state)
    if k < 0.4:
        return gen_clocked(rng, two_state)
    if k < 0.55:
        return gen_struct(rng, two_state)
    g = Gen(rng, two_state)
    g.declare(rng.randint(4, 9), rng.randint(0, 3))
    g.declare_extras()
    body = g.expr_section(rng.randint(10, 30))
    src = ["module top;"] + ["  " + d for d in g.decls] + g.pre + body + ["endmodule", ""]
    return "\n".join(src)


def run(cmd, timeout=30):
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, errors="replace")
        return p.returncode, p.stdout + p.stderr
    except subprocess.TimeoutExpired:
        return -1, "TIMEOUT"


def clean_ivl(out):
    return "\n".join(l for l in out.splitlines() if "$finish called" not in l and not l.startswith("VCD info"))


def drop_same_monitor(out):
    """iverilog's $monitor also prints when only the strength of a net
    changed: drop M lines whose values equal the previous M line's"""
    res, last = [], None
    for l in out.splitlines():
        if l.startswith("M "):
            vals = l.split()[2:]
            if vals == last:
                continue
            last = vals
        res.append(l)
    return "\n".join(res)


def same_tok(a, b):
    if a == b:
        return True
    # iverilog prints a partial-x top hex/octal digit of an operator result
    # as X even when all its bits are x (5'bxxxxx + 1 in %h: Xx); IEEE
    # 1800-2017 21.2.1.3 says x
    if len(a) == len(b) and all(p == q or (p, q) in (("X", "x"), ("Z", "z")) for p, q in zip(a, b)):
        return True
    # reals: iverilog converts integers of more than 53 bits to real with
    # rounding errors and prints -0.0 as 0.0
    try:
        fa, fb = float(a.strip("|")), float(b.strip("|"))
    except ValueError:
        return False
    return fa == fb or abs(fa - fb) <= 1e-12 * max(abs(fa), abs(fb))


def same_line(x, y):
    xs, ys = x.split(), y.split()
    return len(xs) == len(ys) and all(same_tok(a, b) for a, b in zip(xs, ys))


def first_diff(a, b):
    al, bl = a.splitlines(), b.splitlines()
    for i in range(max(len(al), len(bl))):
        x = al[i] if i < len(al) else "<eof>"
        y = bl[i] if i < len(bl) else "<eof>"
        if not same_line(x, y):
            return i, x, y
    return None


def check(seed, two_state):
    rng = random.Random(seed * 2 + (1 if two_state else 0))
    src = gen(rng, two_state)
    os.makedirs(KEEP, exist_ok=True)
    base = os.path.join(KEEP, f"s{seed}{'t' if two_state else ''}")
    with open(base + ".v", "w") as f:
        f.write(src)
    rc, out = run(["iverilog", "-g2012", "-gstrict-expr-width", "-o", base + ".vvp", base + ".v"])
    if rc != 0:
        return [("ivl-compile", out[:500])]
    rc, ref = run(["vvp", "-n", base + ".vvp"])
    if rc != 0 or ref == "TIMEOUT":
        return [("ivl-run", ref[:300])]
    ref = drop_same_monitor(clean_ivl(ref))
    modes = []
    if not two_state:
        if "int" in MODES: modes.append(("int", ["--no-jit"]))
        if "jit" in MODES: modes.append(("jit", ["--jit"]))
    else:
        if "two" in MODES: modes.append(("two", ["--jit", "--two-state"]))
        if "int" in MODES: modes.append(("int", ["--no-jit"]))
    bad = []
    for name, fl in modes:
        rc, out = run([TALOS, "run"] + fl + [base + ".v"])
        out = drop_same_monitor(out)
        d = first_diff(ref, out)
        if d:
            bad.append((name, f"line {d[0]}: ivl={d[1]!r} talos={d[2]!r}"))
    if not bad:
        for ext in (".v", ".vvp"):
            try: os.remove(base + ext)
            except OSError: pass
    return bad


def main():
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 100
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    nbad = 0
    for seed in range(first, first + n):
        for two in (False, True):
            bad = check(seed, two)
            for m, msg in bad:
                nbad += 1
                print(f"seed {seed}{'t' if two else ''} [{m}] {msg}", flush=True)
    print(f"{n} seeds, {nbad} mismatches")
    sys.exit(1 if nbad else 0)


if __name__ == "__main__":
    main()
