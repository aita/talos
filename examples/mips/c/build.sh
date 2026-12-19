#!/bin/bash
# Build the C programs for the talos MIPS core (mipsel, MIPS32, Harvard imem/dmem images).
# outputs go to examples/mips/build/c/: NAME.elf NAME.dis NAME.imem.hex NAME.dmem.hex, plus NAME.host
# (the same program compiled for the host, used by run.sh as an independent reference for the output).
# usage: c/build.sh [prog...]      (default: every *.c except lib.c)
set -e
cd "$(dirname "$0")"
. ../xtask.sh
OUT=../build/c; mkdir -p $OUT
CC=${CC:-clang}
CFLAGS="--target=mipsel-unknown-elf -march=mips32 -O2 -fomit-frame-pointer -mno-abicalls -fno-pic -G0
        -nostdlib -ffreestanding -fno-builtin -mno-check-zero-division -Wall -Wno-builtin-requires-header"
PROGS=${*:-$(ls *.c | grep -v '^lib\.c$' | sed 's/\.c$//')}
$CC $CFLAGS -c crt0.S -o $OUT/crt0.o
$CC $CFLAGS -c lib.c -o $OUT/lib.o
for p in $PROGS; do
  $CC $CFLAGS -c $p.c -o $OUT/$p.o
  ld.lld -m elf32ltsmip -T link.ld --no-relax -o $OUT/$p.elf $OUT/crt0.o $OUT/$p.o $OUT/lib.o
  llvm-objdump -d --no-show-raw-insn $OUT/$p.elf > $OUT/$p.dis
  $XTASK mips mkhex $OUT/$p.elf $OUT/$p.imem.hex $OUT/$p.dmem.hex
  ${HOSTCC:-cc} -O1 -DHOST -fno-builtin -w -o $OUT/$p.host $p.c lib.c
done
