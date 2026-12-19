#!/usr/bin/env python3
"""Differential fuzzing of the JIT: random designs (4-state values, x/z
constants, constant-count loops, case/if, NBA clock domains, blocking
assignments in clocked blocks that change a variable only for a moment,
statements of threads) run in the interpreter and with --jit; outputs must
be equal. A process the interpreter runs counts how often clocked variables
wake it up; compiled processes sensitive to the same signals count how often
they run.

usage: tests/fuzz_jit.py [N_SEEDS] [FIRST_SEED]   (env TALOS, FLAGS, KEEP)

The reference is the interpreter (talos run --no-jit); with REF_FLAGS (and REF_TALOS,
another build, say) it is REF_TALOS run REF_FLAGS instead, e.g. to compare
--jit --two-state against an earlier build:
  REF_TALOS=old/talos REF_FLAGS="--jit --two-state" FLAGS="--jit --two-state" tests/fuzz_jit.py
"""
import os, random, subprocess, sys, tempfile

TALOS = os.environ.get("TALOS", "./target/release/talos")
FLAGS = os.environ.get("FLAGS", "--jit").split()
REF_TALOS = os.environ.get("REF_TALOS", TALOS)
REF_FLAGS = os.environ.get("REF_FLAGS", "--no-jit").split()


def gen(rng):
    nv = rng.randint(3, 8)
    vs = [(f"v{i}", rng.choice([1, 3, 8, 13, 32, 64, 65, 100])) for i in range(nv)]
    W = dict(vs)

    def const(w):
        if rng.random() < 0.25:
            return f"{w}'b" + "".join(rng.choice("01xz") for _ in range(min(w, 12)))
        return f"{w}'h{rng.getrandbits(min(w, 64)):x}"

    # (variables expressions may read; combinational processes read only
    # variables of clocked processes and of earlier combinational ones)
    rd = [n for n, _ in vs]

    def expr(d=0):
        r = rng.random()
        if d > 2 or r < 0.3:
            return rng.choice(rd) if rng.random() < 0.7 else const(rng.choice([1, 4, 8, 16]))
        a, b = expr(d + 1), expr(d + 1)
        k = rng.randint(0, 9)
        if k == 0:
            return f"({a} ? {b} : {expr(d + 1)})"
        if k == 1:
            return f"{{{a}, {b}}}"
        if k == 2:
            return f"(~{a})"
        if k == 3:
            n = rng.choice(rd)
            return f"{n}[{rng.randrange(W[n])}]"
        return f"({a} {rng.choice(['+', '-', '&', '|', '^', '==', '!=', '<', '===', '<<', '>>', '&&', '||'])} {b})"

    def stmt(d, targets, op):
        r = rng.random()
        if d > 1 or r < 0.5:
            t = rng.choice(targets)
            return f"{t} {op} {expr()};"
        if r < 0.7:
            return f"if ({expr()}) begin {stmt(d + 1, targets, op)} end else begin {stmt(d + 1, targets, op)} end"
        if r < 0.85:
            sel = expr()
            items = " ".join(f"{const(4)}: begin {stmt(d + 1, targets, op)} end" for _ in range(rng.randint(1, 3)))
            return f"case ({sel}) {items} default: begin {stmt(d + 1, targets, op)} end endcase"
        t = rng.choice(targets)
        if op == "=":
            # (no reads of the target: the interpreter re-runs an always @*
            # that reads what it writes)
            return f"for (int i = 0; i < {rng.randint(1, min(6, W[t]))}; i++) {t}[i] = ({expr()} + i);"
        return f"for (int i = 0; i < {rng.randint(1, 6)}; i++) {t} {op} {t} + {expr()} + i;"

    ff = [n for n, _ in vs[: nv // 2 + 1]]
    cb = [n for n, _ in vs[nv // 2 + 1:]]
    # variables clocked blocks assign with =, each in one block only: values
    # that change for a moment (b = 5; ... b = old) wake combinational
    # readers in the interpreter, even if the final value is the old one
    nb = rng.choice([0, 0, 1, 2, 3])
    bvs = [(f"b{i}", rng.choice([1, 4, 8, 64, 65, 100])) for i in range(nb)]
    W.update(dict(bvs))
    out = ["module top;", "  reg clk = 0;", "  reg [7:0] mem [0:7];"]
    out += [f"  reg [{w - 1}:0] {n};" for n, w in vs + bvs]
    blocks = [[] for _ in range(rng.randint(1, 3))]
    for n, _ in bvs:
        rng.choice(blocks).append(n)
    for own in blocks:
        # (a clocked block reads only the other blocks' non-blocking targets
        # and its own blocking ones: reading another block's would race)
        rd = ff + own
        body = [stmt(0, ff, "<=") for _ in range(rng.randint(1, 4))]
        for b in own:
            k = rng.randrange(len(body) + 1)
            first = const(W[b]) if rng.random() < 0.5 else expr()
            # (back to x, the value it starts with: the change lasts a moment)
            last = rng.choice([f"{W[b]}'bx", f"{W[b]}'bx", expr(), const(W[b])])
            glitch = [f"{b} = {first};", stmt(1, [b], "="), f"{b} = {last};"]
            if rng.random() < 0.3:
                glitch = [f"if ({expr()}) begin {' '.join(glitch)} end"]
            body[k:k] = glitch
        out.append("  always @(posedge clk) begin " + " ".join(body) + " end")
    rd = ff + [n for n, _ in bvs]
    for n in cb:
        body = f"{n} = {expr()}; {stmt(1, [n], '=')}"
        if bvs and rng.random() < 0.5:
            # (=== tells whether it ran: x inputs give known results)
            b, w = rng.choice(bvs)
            body = f"{n} = ({b} === {w}'bx) + {expr()}; {stmt(1, [n], '=')}"
        # (always @* with a for loop: the interpreter's sensitivity includes
        # the loop variable, and the process wakes itself up forever)
        kw = "always_comb" if "for (" in body else "always @*"
        out.append(f"  {kw} begin {body} end")
        rd.append(n)
    # a process the interpreter runs (real arithmetic) counting how often
    # clocked variables wake it: on every change, even one lasting a moment
    watch = rng.sample(ff + [n for n, _ in bvs], rng.randint(0, min(3, len(ff) + nb)))
    if watch:
        out.append("  real wk = 0;")
        out.append("  always @* wk = wk + 1.0" + "".join(f" + ({n} !== {W[n]}'bx)" for n in watch) + ";")
    # several processes sensitive to the same signals, counting how often
    # they run: only when a signal they wait on changes (the settle pass
    # after a clock edge must not run them again, nor must another reader
    # of the signal running wake them)
    # (combinational signals assigned once: one assigned twice changes for a
    # moment whenever it runs, which compiled code does not report; none
    # that depend on blocking targets: see below)
    rd_all, rd = rd, list(ff)
    pool = ff + [n for n, _ in bvs]
    for i in range(rng.randint(0, 2)):
        g = f"g{i}"
        W[g] = rng.choice([1, 4, 8, 65])
        out.append(f"  wire [{W[g] - 1}:0] {g} = {expr()};" if rng.random() < 0.5 else f"  reg [{W[g] - 1}:0] {g}; always @* {g} = {expr()};")
        pool.append(g)
    rd = rd_all
    sigs = rng.sample(pool, rng.randint(0, min(2, len(pool))))
    cnt = []
    for i in range(rng.randint(2, 5) if sigs else 0):
        c = f"c{i}"
        cnt.append(c)
        out.append(f"  integer {c} = 0;")
        sg = rng.sample(sigs, rng.randint(1, len(sigs)))
        k = rng.randint(0, 2)
        if k == 0:
            out.append(f"  always @({' or '.join(sg)}) {c} = {c} + 1;")
        elif k == 1:
            out.append(f"  reg [3:0] e{i};")
            out.append(f"  always @* begin {c} = {c} + 1; e{i} = " + " ^ ".join(f"{n}[0]" for n in sg) + "; end")
        else:
            out.append(f"  always @({' or '.join(sg)}) {c} = {c} + ({sg[0]} === {W[sg[0]]}'bx) + 1;")
    if bvs:
        # (combinational values that depend on blocking targets change in
        # the same time step as the clock edge: reading them would race)
        rd = list(ff)
    out.append("  always @(posedge clk) mem[v0[2:0]] <= " + expr() + ";")
    out.append("  initial begin")
    # (some clocked variables start x and may stay x: a settled always @*
    # whose inputs never change must not run, as in the interpreter)
    out += [f"    {n} = {w}'h{rng.getrandbits(min(w, 64)):x};" for n, w in vs[: nv // 2 + 1] if rng.random() < 0.6]
    out.append(f"    repeat ({rng.randint(5, 40)}) begin")
    out.append("      #1 clk = 1; #1 clk = 0;")
    out.append(f"      {rng.choice(ff)} = {expr()};")
    out.append('      $display("' + " ".join(rng.choice(["%b", "%h", "%d"]) for _ in range(nv + nb + 1)) + '", ' + ", ".join(n for n, _ in vs + bvs) + ", mem[v0[2:0]]);")
    if watch:
        out.append('      $display("wk %0.0f", wk);')
    if cnt:
        out.append('      $display("cnt' + " %0d" * len(cnt) + '", ' + ", ".join(cnt) + ");")
    out.append("    end")
    out.append("    $finish;")
    out.append("  end")
    out.append("endmodule")
    return "\n".join(out) + "\n"


def run(path, flags, talos=TALOS):
    try:
        r = subprocess.run([talos, "run", *flags, path], capture_output=True, text=True, timeout=5)
        return r.stdout + r.stderr
    except subprocess.TimeoutExpired:
        return "TIMEOUT"


def main():
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 200
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    bad = skipped = 0
    d = tempfile.mkdtemp(prefix="fuzz_jit")
    for s in range(first, first + n):
        src = gen(random.Random(s))
        p = os.path.join(d, f"f{s}.sv")
        open(p, "w").write(src)
        a = run(p, REF_FLAGS, REF_TALOS)
        if a == "TIMEOUT" or "error" in a.lower():
            skipped += 1
            continue  # not a usable design (e.g. combinational loop)
        b = run(p, FLAGS)
        if a != b:
            bad += 1
            print(f"seed {s}: outputs differ ({p})")
        elif not os.environ.get("KEEP"):
            os.remove(p)
    print(f"fuzz_jit: {n} seeds, {skipped} skipped (interpreter timeout or error), {bad} mismatches")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
