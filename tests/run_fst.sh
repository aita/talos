#!/bin/bash
# FST waveform output: every tests/fst/*.sv is simulated twice, writing VCD and
# (with --fst) FST; the FST file is converted back with GTKWave's fst2vcd and
# both dumps must hold the same value changes per signal (cargo xtask vcd-cmp;
# so must the FST file of --wave;
# XTASK = a built xtask binary, default: built here).
cd "$(dirname "$0")/.."
TALOS=${TALOS:-./target/release/talos}
case "$TALOS" in /*) ;; *) TALOS=$PWD/$TALOS ;; esac
OUT=${OUT:-/tmp/talos-fst}; mkdir -p "$OUT"
if ! command -v fst2vcd >/dev/null; then echo "FST: fst2vcd not found (apt install gtkwave), skipped"; exit 0; fi
if [ -z "$XTASK" ]; then
  cargo build -q --release -p xtask || { echo "FST: xtask build failed"; exit 1; }
  XTASK=${CARGO_TARGET_DIR:-target}/release/xtask
  case "$XTASK" in /*) ;; *) XTASK=$PWD/$XTASK ;; esac
fi
pass=0; fail=0
# RESULTS=FILE: also append one "PASS name" / "FAIL name" line per test to FILE
rec() { [ -n "$RESULTS" ] && echo "$1 $2" >> "$RESULTS"; return 0; }
for f in tests/fst/*.sv; do
  n=$(basename "$f" .sv)
  (cd "$OUT" && $TALOS run $FLAGS "$OLDPWD/$f" > "$n.vcd.out" 2>&1 && mv dump.vcd "$n.vcd" \
     && $TALOS run $FLAGS --fst "$OLDPWD/$f" > "$n.fst.out" 2>&1 && mv dump.vcd "$n.fst" \
     && fst2vcd "$n.fst" > "$n.fst.vcd" 2>/dev/null \
     && $TALOS run $FLAGS --wave "$n.wave.fst" "$OLDPWD/$f" > "$n.wave.out" 2>&1 \
     && fst2vcd "$n.wave.fst" > "$n.wave.vcd" 2>/dev/null)
  if "$XTASK" vcd-cmp "$OUT/$n.vcd" "$OUT/$n.fst.vcd" && "$XTASK" vcd-cmp "$OUT/$n.vcd" "$OUT/$n.wave.vcd"; then pass=$((pass+1)); rec PASS "$n"; else fail=$((fail+1)); rec FAIL "$n"; echo "--- $n"; fi
done
echo "FST: $pass passed, $fail failed"
[ $fail -eq 0 ]
