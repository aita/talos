#!/usr/bin/env python3
"""Instruction-set reference model for the talos MIPS example (MIPS32 subset, little-endian, branch delay slots).

usage:
  golden.py run IMEM.hex [DMEM.hex]   run the images, print MMIO output exactly like tb.sv (without the halt line)
  golden.py expect NAME               expected output of progs/NAME.s computed directly in Python (cross-check)

Memory model (must match mips_cpu.sv / tb.sv):
  imem: IMEM_WORDS words, indexed by pc[.. :2] (mirrors); dmem: DMEM_WORDS words, indexed by addr[.. :2] (mirrors)
  MMIO when addr[31:16] == 0xFFFF:  +0 print int, +4 print char, +8 halt, +0x10 UART byte, +0x14 UART status (reads 0)
  div/divu by zero: quotient = all ones (negated if signs differ), remainder = dividend (the RTL's restoring divider)
"""
import sys

IMEM_WORDS = 16384
DMEM_WORDS = 16384
M = 0xFFFFFFFF


def s32(x):
    return x - (1 << 32) if x & 0x80000000 else x


def load_hex(path, n):
    words = []
    if path:
        for ln in open(path):
            ln = ln.split("//")[0].strip()
            if not ln:
                continue
            if ln.startswith("@"):
                addr = int(ln[1:], 16)
                words.extend([0] * (addr - len(words)))
                continue
            words.extend(int(t, 16) for t in ln.split())
    if len(words) > n:
        raise SystemExit(f"{path}: {len(words)} words > {n}")
    return words + [0] * (n - len(words))


def udiv(n, d):
    if d == 0:
        return M, n
    return n // d, n % d


def run(imem_path, dmem_path=None, max_steps=500_000_000, out=sys.stdout):
    imem = load_hex(imem_path, IMEM_WORDS)
    dmem = load_hex(dmem_path, DMEM_WORDS)
    im, dm = IMEM_WORDS - 1, DMEM_WORDS - 1
    r = [0] * 32
    hi = lo = 0
    pc, npc = 0, 4
    steps = 0
    w = out.write
    while steps < max_steps:
        ins = imem[(pc >> 2) & im]
        cur = pc
        pc = npc
        npc = (npc + 4) & M
        steps += 1
        op = ins >> 26
        rs = (ins >> 21) & 31
        rt = (ins >> 16) & 31
        a = r[rs]
        b = r[rt]
        dst = None
        val = 0
        if op == 0:
            fn = ins & 63
            rd = (ins >> 11) & 31
            sh = (ins >> 6) & 31
            if fn == 0x21 or fn == 0x20: dst, val = rd, (a + b) & M
            elif fn == 0x23 or fn == 0x22: dst, val = rd, (a - b) & M
            elif fn == 0x00: dst, val = rd, (b << sh) & M
            elif fn == 0x02: dst, val = rd, b >> sh
            elif fn == 0x03: dst, val = rd, (s32(b) >> sh) & M
            elif fn == 0x04: dst, val = rd, (b << (a & 31)) & M
            elif fn == 0x06: dst, val = rd, b >> (a & 31)
            elif fn == 0x07: dst, val = rd, (s32(b) >> (a & 31)) & M
            elif fn == 0x24: dst, val = rd, a & b
            elif fn == 0x25: dst, val = rd, a | b
            elif fn == 0x26: dst, val = rd, a ^ b
            elif fn == 0x27: dst, val = rd, ~(a | b) & M
            elif fn == 0x2a: dst, val = rd, int(s32(a) < s32(b))
            elif fn == 0x2b: dst, val = rd, int(a < b)
            elif fn == 0x08: npc = a
            elif fn == 0x09: dst, val = rd, (cur + 8) & M; npc = a
            elif fn == 0x0a:
                if b == 0: dst, val = rd, a
            elif fn == 0x0b:
                if b != 0: dst, val = rd, a
            elif fn == 0x10: dst, val = rd, hi
            elif fn == 0x12: dst, val = rd, lo
            elif fn == 0x11: hi = a
            elif fn == 0x13: lo = a
            elif fn == 0x18:
                p = (s32(a) * s32(b)) & 0xFFFFFFFFFFFFFFFF; hi, lo = p >> 32, p & M
            elif fn == 0x19:
                p = a * b; hi, lo = p >> 32, p & M
            elif fn == 0x1a:
                q, rm = udiv(abs(s32(a)), abs(s32(b)))
                lo = (-q if (a ^ b) & 0x80000000 else q) & M
                hi = (-rm if a & 0x80000000 else rm) & M
            elif fn == 0x1b:
                lo, hi = udiv(a, b)
            else:
                raise SystemExit(f"golden: unknown SPECIAL funct {fn:#x} at pc {cur:#x} ({ins:08x})")
        elif op == 0x09 or op == 0x08:
            dst, val = rt, (a + (ins & 0xFFFF) - ((ins & 0x8000) << 1)) & M
        elif op in (0x20, 0x21, 0x23, 0x24, 0x25):  # loads
            ad = (a + (ins & 0xFFFF) - ((ins & 0x8000) << 1)) & M
            word = 0 if ad >> 16 == 0xFFFF else dmem[(ad >> 2) & dm]
            if op == 0x23: v = word
            elif op == 0x20: v = (word >> (8 * (ad & 3))) & 0xFF; v = (v - 0x100 if v & 0x80 else v) & M
            elif op == 0x24: v = (word >> (8 * (ad & 3))) & 0xFF
            elif op == 0x21: v = (word >> (16 * ((ad >> 1) & 1))) & 0xFFFF; v = (v - 0x10000 if v & 0x8000 else v) & M
            else: v = (word >> (16 * ((ad >> 1) & 1))) & 0xFFFF
            dst, val = rt, v
        elif op in (0x28, 0x29, 0x2b):  # stores
            ad = (a + (ins & 0xFFFF) - ((ins & 0x8000) << 1)) & M
            if ad >> 16 == 0xFFFF:
                k = (ad >> 2) & 7
                if k == 0: w(f"{s32(b)}\n")
                elif k == 1 or k == 4: w(chr(b & 0xFF))
                elif k == 2: return steps - 1  # = RTL instret (the halt store itself does not retire)
            else:
                i = (ad >> 2) & dm
                if op == 0x2b: dmem[i] = b
                elif op == 0x28:
                    s = 8 * (ad & 3); dmem[i] = (dmem[i] & ~(0xFF << s) & M) | ((b & 0xFF) << s)
                else:
                    s = 16 * ((ad >> 1) & 1); dmem[i] = (dmem[i] & ~(0xFFFF << s) & M) | ((b & 0xFFFF) << s)
        elif op == 0x0f: dst, val = rt, (ins & 0xFFFF) << 16
        elif op == 0x0d: dst, val = rt, a | (ins & 0xFFFF)
        elif op == 0x0c: dst, val = rt, a & (ins & 0xFFFF)
        elif op == 0x0e: dst, val = rt, a ^ (ins & 0xFFFF)
        elif op == 0x0a: dst, val = rt, int(s32(a) < (ins & 0xFFFF) - ((ins & 0x8000) << 1))
        elif op == 0x0b: dst, val = rt, int(a < ((ins & 0xFFFF) - ((ins & 0x8000) << 1)) & M)
        elif op in (0x04, 0x05, 0x06, 0x07, 0x01):
            if op == 0x04: t = a == b
            elif op == 0x05: t = a != b
            elif op == 0x06: t = s32(a) <= 0
            elif op == 0x07: t = s32(a) > 0
            else:
                t = (a >> 31) == 0 if rt & 1 else (a >> 31) == 1
                if rt & 0x10: dst, val = 31, (cur + 8) & M
            if t:
                npc = (cur + 4 + (((ins & 0xFFFF) - ((ins & 0x8000) << 1)) << 2)) & M
        elif op == 0x02: npc = ((cur + 4) & 0xF0000000) | ((ins & 0x3FFFFFF) << 2)
        elif op == 0x03:
            dst, val = 31, (cur + 8) & M
            npc = ((cur + 4) & 0xF0000000) | ((ins & 0x3FFFFFF) << 2)
        elif op == 0x1c:
            fn = ins & 63
            rd = (ins >> 11) & 31
            if fn == 0x02: dst, val = rd, (a * b) & M
            elif fn in (0x00, 0x01, 0x04, 0x05):
                p = s32(a) * s32(b) if fn in (0, 4) else a * b
                acc = (hi << 32) | lo
                acc = (acc + p if fn < 4 else acc - p) & 0xFFFFFFFFFFFFFFFF
                hi, lo = acc >> 32, acc & M
            elif fn == 0x20 or fn == 0x21:
                x = a if fn == 0x20 else ~a & M
                dst, val = rd, 32 - x.bit_length()
            else:
                raise SystemExit(f"golden: unknown SPECIAL2 funct {fn:#x} at pc {cur:#x}")
        else:
            raise SystemExit(f"golden: unknown opcode {op:#x} at pc {cur:#x} ({ins:08x})")
        if dst:
            r[dst] = val
    w("timeout\n")
    return steps


def expected(name):
    """outputs of the hand-written asm programs, computed independently of any MIPS model"""
    def fib(n): return n if n < 2 else fib(n - 1) + fib(n - 2)
    if name == "hello": return "Hi\n55\n-55\n"
    if name == "fib": return "".join(f"{fib(i)}\n" for i in range(21))
    if name == "sort":
        s, a = 12345, []
        for i in range(200):
            s = (s * 1103515245 + 12345) & M
            a.append((s >> 8) & 0xFFFF)
        a.sort()
        chk = s32(sum(v * (i + 1) for i, v in enumerate(a)) & M)
        return f"{chk}\n1\n{a[0]}\n{a[199]}\n"
    if name == "sieve":
        fl = [True] * 3000; fl[0] = fl[1] = False
        for i in range(2, 3000):
            if i * i >= 3000: break
            if fl[i]:
                for j in range(i * i, 3000, i): fl[j] = False
        ps = [i for i in range(3000) if fl[i]]
        return f"{len(ps)}\n{ps[-1]}\n"
    if name == "isa":  # hand-checked values (see the comments in progs/isa.s); 604 / 668 are link addresses
        v = [-69, 170, -30567, 43707, 295248435, 51, -16384, 268435392, -64, 1023, -64513, 1, 0, 1, 305397760,
             77, 77, 36, 25, 32, 22, -21, -1, 1, 0, 2, -2, -1, 1431655763, 0, -2147483648, -1, 3, 135, -18, -8,
             -27, -6, 2147483621, -27, 37, 604, 1000, 42, 668, 7, 295248436]
        return "".join(f"{x}\n" for x in v)
    return None


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "run":
        n = run(sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else None)
        sys.stdout.flush()
        print(f"golden: instret={n}", file=sys.stderr)
    elif len(sys.argv) == 3 and sys.argv[1] == "expect":
        e = expected(sys.argv[2])
        if e is None: sys.exit(1)
        sys.stdout.write(e)
    else:
        print(__doc__); sys.exit(2)
