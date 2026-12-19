#!/bin/bash
# FST waveform output: every tests/fst/*.sv is simulated twice, writing VCD and
# (with --fst) FST; the FST file is converted back with GTKWave's fst2vcd and
# both dumps must hold the same value changes per signal.
cd "$(dirname "$0")/.."
TALOS=${TALOS:-./target/release/talos}
OUT=${OUT:-/tmp/talos-fst}; mkdir -p "$OUT"
if ! command -v fst2vcd >/dev/null; then echo "FST: fst2vcd not found (apt install gtkwave), skipped"; exit 0; fi
pass=0; fail=0
for f in tests/fst/*.sv; do
  n=$(basename "$f" .sv)
  (cd "$OUT" && $OLDPWD/$TALOS run $FLAGS "$OLDPWD/$f" > "$n.vcd.out" 2>&1 && mv dump.vcd "$n.vcd" \
     && $OLDPWD/$TALOS run $FLAGS --fst "$OLDPWD/$f" > "$n.fst.out" 2>&1 && mv dump.vcd "$n.fst" \
     && fst2vcd "$n.fst" > "$n.fst.vcd" 2>/dev/null)
  if python3 -I tests/vcd_cmp.py "$OUT/$n.vcd" "$OUT/$n.fst.vcd"; then pass=$((pass+1)); else fail=$((fail+1)); echo "--- $n"; fi
done
echo "FST: $pass passed, $fail failed"
