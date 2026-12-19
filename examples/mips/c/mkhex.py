#!/usr/bin/env python3
"""ELF32 little-endian -> imem / dmem $readmemh images (one 32-bit word per line, little-endian words).
Allocated PROGBITS sections below DMEM_BASE go to imem (address 0), the rest to dmem (relative to DMEM_BASE).
usage: mkhex.py prog.elf imem.hex dmem.hex"""
import struct, sys
DMEM_BASE = 0x10000000
SHF_ALLOC, SHT_NOBITS = 2, 8

def sections(elf):
    assert elf[:4] == b"\x7fELF" and elf[4] == 1 and elf[5] == 1, "need ELF32 little-endian"
    shoff, = struct.unpack_from("<I", elf, 0x20)
    shentsize, shnum = struct.unpack_from("<HH", elf, 0x2E)
    for i in range(shnum):
        _, typ, flags, addr, off, size = struct.unpack_from("<IIIIII", elf, shoff + i * shentsize)
        if flags & SHF_ALLOC and typ != SHT_NOBITS and size:
            yield addr, elf[off:off + size]

def write(path, image):
    image = bytes(image) + b"\0" * (-len(image) % 4)
    words = struct.unpack(f"<{len(image) // 4}I", image) or (0,)
    open(path, "w").write("".join(f"{w:08x}\n" for w in words))
    return len(words)

if __name__ == "__main__":
    elf = open(sys.argv[1], "rb").read()
    imem, dmem = bytearray(), bytearray()
    for addr, data in sections(elf):
        mem, base = (imem, 0) if addr < DMEM_BASE else (dmem, DMEM_BASE)
        a = addr - base
        if len(mem) < a + len(data): mem.extend(b"\0" * (a + len(data) - len(mem)))
        mem[a:a + len(data)] = data
    ni, nd = write(sys.argv[2], imem), write(sys.argv[3], dmem)
    print(f"{sys.argv[1]}: imem {ni} words, dmem {nd} words", file=sys.stderr)
