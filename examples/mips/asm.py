#!/usr/bin/env python3
"""Tiny MIPS32 assembler for the talos MIPS example.
Real MIPS semantics: every branch / jump has a delay slot, and the assembler does NOT fill it
(no .set reorder): the instruction written after a branch always executes. Put a nop there if needed.
Multi-word pseudo-instructions (li, la, blt, bge) must not be placed in a delay slot.
usage: asm.py prog.s out.hex"""
import sys, re
REGS = {n: i for i, n in enumerate("zero at v0 v1 a0 a1 a2 a3 t0 t1 t2 t3 t4 t5 t6 t7 s0 s1 s2 s3 s4 s5 s6 s7 t8 t9 k0 k1 gp sp fp ra".split())}
# SPECIAL rd, rs, rt
R3 = {"add": 0x20, "addu": 0x21, "sub": 0x22, "subu": 0x23, "and": 0x24, "or": 0x25, "xor": 0x26, "nor": 0x27,
      "slt": 0x2a, "sltu": 0x2b, "movz": 0x0a, "movn": 0x0b}
SHIFT = {"sll": 0, "srl": 2, "sra": 3}            # rd, rt, shamt
SHIFTV = {"sllv": 4, "srlv": 6, "srav": 7}        # rd, rt, rs
HILO2 = {"mult": 0x18, "multu": 0x19, "div": 0x1a, "divu": 0x1b}   # rs, rt
MAC = {"madd": 0, "maddu": 1, "msub": 4, "msubu": 5}              # SPECIAL2 rs, rt
IMM = {"addi": 8, "addiu": 9, "slti": 10, "sltiu": 11, "andi": 12, "ori": 13, "xori": 14}
MEM = {"lb": 0x20, "lh": 0x21, "lw": 0x23, "lbu": 0x24, "lhu": 0x25, "sb": 0x28, "sh": 0x29, "sw": 0x2b}
BR2 = {"beq": 4, "bne": 5}
BR1 = {"blez": (6, 0), "bgtz": (7, 0), "bltz": (1, 0), "bgez": (1, 1), "bltzal": (1, 16), "bgezal": (1, 17)}
def reg(s):
    s = s.strip().lstrip("$")
    return int(s) if s.isdigit() else REGS[s]
def num(s, labels):
    s = s.strip()
    if s in labels: return labels[s]
    return int(s, 0)
def expand(op, a):
    """pseudo-instructions -> list of (op, args)"""
    if op == "nop": return [("sll", ["$zero", "$zero", "0"])]
    if op == "move": return [("addu", [a[0], a[1], "$zero"])]
    if op == "b": return [("beq", ["$zero", "$zero", a[0]])]
    if op == "bal": return [("bgezal", ["$zero", a[0]])]
    if op == "beqz": return [("beq", [a[0], "$zero", a[1]])]
    if op == "bnez": return [("bne", [a[0], "$zero", a[1]])]
    if op == "neg": return [("subu", [a[0], "$zero", a[1]])]
    if op == "not": return [("nor", [a[0], a[1], "$zero"])]
    if op in ("li", "la"): return [("lui", [a[0], f"%hi({a[1]})"]), ("ori", [a[0], a[0], f"%lo({a[1]})"])]
    if op == "blt": return [("slt", ["$at", a[0], a[1]]), ("bne", ["$at", "$zero", a[2]])]
    if op == "bge": return [("slt", ["$at", a[0], a[1]]), ("beq", ["$at", "$zero", a[2]])]
    if op == "jalr" and len(a) == 1: return [("jalr", ["$ra", a[0]])]
    return [(op, a)]
def assemble(src):
    lines = []
    for ln in src.splitlines():
        ln = ln.split("#")[0].strip()
        while ":" in ln:
            lab, ln = ln.split(":", 1); lines.append(("label", lab.strip())); ln = ln.strip()
        if ln:
            parts = ln.split(None, 1)
            args = [x.strip() for x in parts[1].split(",")] if len(parts) > 1 else []
            for e in expand(parts[0], args): lines.append(e)
    labels, pc = {}, 0
    for op, a in lines:
        if op == "label": labels[a] = pc
        else: pc += 4
    def val(s):
        m = re.fullmatch(r"%(hi|lo)\((.*)\)", s)
        if m:
            v = num(m.group(2), labels) & 0xFFFFFFFF
            return (v >> 16) if m.group(1) == "hi" else (v & 0xFFFF)
        return num(s, labels)
    def boff(s): return ((val(s) - (pc + 4)) >> 2) & 0xFFFF
    words, pc = [], 0
    for op, a in lines:
        if op == "label": continue
        if op in R3: w = (reg(a[1]) << 21) | (reg(a[2]) << 16) | (reg(a[0]) << 11) | R3[op]
        elif op in SHIFT: w = (reg(a[1]) << 16) | (reg(a[0]) << 11) | ((val(a[2]) & 31) << 6) | SHIFT[op]
        elif op in SHIFTV: w = (reg(a[2]) << 21) | (reg(a[1]) << 16) | (reg(a[0]) << 11) | SHIFTV[op]
        elif op in HILO2: w = (reg(a[0]) << 21) | (reg(a[1]) << 16) | HILO2[op]
        elif op in ("mfhi", "mflo"): w = (reg(a[0]) << 11) | (0x10 if op == "mfhi" else 0x12)
        elif op in ("mthi", "mtlo"): w = (reg(a[0]) << 21) | (0x11 if op == "mthi" else 0x13)
        elif op == "jr": w = (reg(a[0]) << 21) | 8
        elif op == "jalr": w = (reg(a[1]) << 21) | (reg(a[0]) << 11) | 9
        elif op == "mul": w = (0x1c << 26) | (reg(a[1]) << 21) | (reg(a[2]) << 16) | (reg(a[0]) << 11) | 2
        elif op in ("clz", "clo"): w = (0x1c << 26) | (reg(a[1]) << 21) | (reg(a[0]) << 16) | (reg(a[0]) << 11) | (0x20 if op == "clz" else 0x21)
        elif op in MAC: w = (0x1c << 26) | (reg(a[0]) << 21) | (reg(a[1]) << 16) | MAC[op]
        elif op in MEM:
            m = re.fullmatch(r"(.*)\((.*)\)", a[1]); off = val(m.group(1)) if m.group(1).strip() else 0
            w = (MEM[op] << 26) | (reg(m.group(2)) << 21) | (reg(a[0]) << 16) | (off & 0xFFFF)
        elif op in BR2: w = (BR2[op] << 26) | (reg(a[0]) << 21) | (reg(a[1]) << 16) | boff(a[2])
        elif op in BR1: o, rt = BR1[op]; w = (o << 26) | (reg(a[0]) << 21) | (rt << 16) | boff(a[1])
        elif op == "lui": w = (15 << 26) | (reg(a[0]) << 16) | (val(a[1]) & 0xFFFF)
        elif op in IMM: w = (IMM[op] << 26) | (reg(a[1]) << 21) | (reg(a[0]) << 16) | (val(a[2]) & 0xFFFF)
        elif op in ("j", "jal"): w = ((2 if op == "j" else 3) << 26) | ((val(a[0]) >> 2) & 0x3FFFFFF)
        elif op == ".word": w = val(a[0]) & 0xFFFFFFFF
        else: raise SystemExit(f"unknown op {op}")
        words.append(w); pc += 4
    return words
if __name__ == "__main__":
    ws = assemble(open(sys.argv[1]).read())
    open(sys.argv[2], "w").write("\n".join(f"{w:08x}" for w in ws) + "\n")
    print(f"{sys.argv[1]}: {len(ws)} words", file=sys.stderr)
