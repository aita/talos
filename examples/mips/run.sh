#!/bin/bash
# Run every program (hand-written asm in progs/, C in c/) on talos, iverilog (vvp) and Verilator and check:
#   - each simulator's output == the golden ISA reference model's output (cargo xtask mips golden)
#   - instret reported by the RTL == instructions retired by the golden model
#   - cycles identical on all three simulators
#   - golden itself against an independent reference: independently computed values (asm) / the host-compiled C (C)
# then run the UART testbench (tb_uart.sv) on each simulator.
# env: SV (talos binary), TALOS_FLAGS (e.g. --no-jit), W (work dir, default build/run), PROGS / CPROGS (subsets), NO_C=1, NO_VL=1,
#      XTASK (a built xtask binary, for the assembler / golden model / ELF converter; default: built here)
cd "$(dirname "$0")"
ROOT=$PWD
. ./xtask.sh || exit 1
SV=${SV:-$ROOT/../../target/release/talos}
W=${W:-build/run}; mkdir -p $W; W=$(cd $W && pwd)
SRC="$ROOT/mips_cpu.sv $ROOT/tb.sv"
USRC="$ROOT/mips_cpu.sv $ROOT/uart_tx.sv $ROOT/tb_uart.sv"

iverilog -g2012 -o $W/cpu.vvp $SRC 2>/dev/null || { echo "iverilog build failed"; exit 1; }
iverilog -g2012 -s tb_uart -o $W/uart.vvp $USRC 2>/dev/null || { echo "iverilog build (uart) failed"; exit 1; }
VL=
if [ -z "$NO_VL" ] && command -v verilator >/dev/null; then
  VL=1
  for t in tb tb_uart; do
    s=$SRC; [ $t = tb_uart ] && s=$USRC
    if [ ! -x $W/vl_$t/V$t ] || [ -n "$(find $s -newer $W/vl_$t/V$t)" ]; then
      verilator --binary --timing -O3 -Wno-fatal -Wno-lint -Wno-style --top-module $t -Mdir $W/vl_$t $s \
        > $W/vl_$t.log 2>&1 || { echo "verilator build failed ($t), see $W/vl_$t.log"; VL=; }
    fi
  done
fi
if [ -z "$NO_C" ]; then c/build.sh $CPROGS 2>$W/cbuild.log >&2 || { cat $W/cbuild.log; echo "C build failed"; exit 1; }; fi

# t CMD... : run CMD in $W, output to $W/out.tmp, print the wall time
t() { local a=$(date +%s.%N); (cd $W && "$@" > $W/out.tmp 2>/dev/null); local b=$(date +%s.%N); awk "BEGIN{printf \"%.2fs\", $b-$a}"; }

fail=0
printf "%-11s %10s %10s %5s %8s %8s %8s %8s  %s\n" prog cycles instret CPI golden talos vvp verilator result
run_one() {  # name imem.hex dmem.hex refkind(asm|c)
  local name=$1 imem=$2 dmem=$3 ref=$4 ok=OK p=${1//\//_}
  cp $imem $W/prog.hex; if [ -n "$dmem" ]; then cp $dmem $W/data.hex; else echo 00000000 > $W/data.hex; fi
  local tg=$(t sh -c "$XTASK mips golden run prog.hex data.hex 2>$W/gold.err")
  cp $W/out.tmp $W/$p.gold
  local gi=$(sed -n 's/^golden: instret=//p' $W/gold.err)
  # independent reference for golden itself
  if [ $ref = asm ]; then $XTASK mips golden expect $name > $W/$p.ref
  else ./build/$name.host > $W/$p.ref; fi
  diff -q $W/$p.gold $W/$p.ref >/dev/null || ok="golden!=ref"
  local ts=$(t $SV run $TALOS_FLAGS $SRC); grep -v -E '^\$finish' $W/out.tmp > $W/$p.talos
  local tv=$(t vvp -n $W/cpu.vvp); grep -v -E '\$finish called|WARNING' $W/out.tmp > $W/$p.vvp
  local tl=-; if [ -n "$VL" ]; then tl=$(t $W/vl_tb/Vtb); grep -v -E '^- |finish' $W/out.tmp > $W/$p.vl; fi
  local sims="talos vvp"; [ -n "$VL" ] && sims="$sims vl"
  for s in $sims; do
    grep -v '^halt: ' $W/$p.$s | diff -q - $W/$p.gold >/dev/null || ok="$ok $s!=golden"
    grep -q "^halt: .* instret=$gi\$" $W/$p.$s || ok="$ok $s:instret"
  done
  diff -q $W/$p.talos $W/$p.vvp >/dev/null || ok="$ok talos!=vvp"
  [ -n "$VL" ] && { diff -q $W/$p.vvp $W/$p.vl >/dev/null || ok="$ok vvp!=verilator"; }
  [ "$ok" = OK ] || fail=1
  local cyc=$(sed -n 's/^halt: cycles=\([0-9]*\).*/\1/p' $W/$p.vvp) ins=$(sed -n 's/^halt: .*instret=\([0-9]*\)/\1/p' $W/$p.vvp)
  local cpi=-; [ -n "$ins" ] && [ "$ins" != 0 ] && cpi=$(awk "BEGIN{printf \"%.2f\", $cyc/$ins}")
  printf "%-11s %10s %10s %5s %8s %8s %8s %8s  %s\n" $name "$cyc" "$ins" "$cpi" $tg $ts $tv $tl "$ok"
}
for p in ${PROGS:-hello fib sort sieve isa}; do
  $XTASK mips asm progs/$p.s progs/$p.hex 2>/dev/null || { echo "asm failed: $p"; fail=1; continue; }
  run_one $p progs/$p.hex "" asm
done
if [ -z "$NO_C" ]; then
  for p in ${CPROGS:-hello crc32 qsort muldiv bench}; do run_one c/$p build/c/$p.imem.hex build/c/$p.dmem.hex c; done
fi

# UART line check (CPU + uart_tx at 8 clocks/bit running c/hello)
if [ -z "$NO_C" ]; then
  cp build/c/hello.imem.hex $W/prog.hex; cp build/c/hello.dmem.hex $W/data.hex
  ok=OK; res=
  ts=$(t $SV run $TALOS_FLAGS --top tb_uart $USRC); grep -q 'PASS' $W/out.tmp || ok="$ok talos:FAIL"; res=$(grep -o 'sent=.*errors=[0-9]*' $W/out.tmp)
  tv=$(t vvp -n $W/uart.vvp); grep -q 'PASS' $W/out.tmp || ok="$ok vvp:FAIL"
  tl=-; if [ -n "$VL" ]; then tl=$(t $W/vl_tb_uart/Vtb_uart); grep -q 'PASS' $W/out.tmp || ok="$ok verilator:FAIL"; fi
  [ "$ok" = OK ] || fail=1
  printf "%-11s %-36s %8s %8s %8s  %s\n" uart_tx "${res:-no result}" $ts $tv $tl "$ok"
fi
exit $fail
