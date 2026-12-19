#!/bin/bash
# Benchmarks: wall time of talos (interpreter and --jit) and iverilog on fixed
# workloads; every output is checked against iverilog's.
cd "$(dirname "$0")/.."
TALOS=${TALOS:-$PWD/target/release/talos}
W=${W:-/tmp/talos-bench}; mkdir -p $W
t() { local a=$(date +%s.%N); "$@" > $W/out.tmp 2>/dev/null; local b=$(date +%s.%N); awk "BEGIN{printf \"%.2fs\", $b-$a}"; }
printf "%-10s %9s %9s %9s  %s\n" bench vvp talos talos-jit result
for f in tests/bench/*.sv; do
  n=$(basename $f .sv)
  [ -n "$QUICK" ] && [ $n = scale_256 ] && continue
  iverilog -g2012 -o $W/$n.vvp $f || continue
  tv=$(t vvp -n $W/$n.vvp); grep -v finish $W/out.tmp > $W/$n.ref
  ti=$(t $TALOS run $f); cp $W/out.tmp $W/$n.int
  tj=$(t $TALOS run --jit $f); cp $W/out.tmp $W/$n.jit
  ok=OK; diff -q $W/$n.ref $W/$n.int >/dev/null || ok="$ok interp!=vvp"; diff -q $W/$n.ref $W/$n.jit >/dev/null || ok="$ok jit!=vvp"
  printf "%-10s %9s %9s %9s  %s\n" $n $tv $ti $tj "$ok"
done
