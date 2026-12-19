#!/bin/bash
# UVM testbenches (tests/uvm/*.sv) run with the Accellera UVM library against
# their expected output (tests/uvm/NAME.expect, or NAME.TEST.expect for each
# test named in a `// uvm-tests: T1 T2 ...` line, run with +UVM_TESTNAME=T).
# The library is not part of this repository: set UVM_HOME to a checkout of
# https://github.com/accellera-official/uvm-core (2020.3.1); without it the
# tests are skipped. Paths below UVM_HOME are printed as $UVM_HOME.
cd "$(dirname "$0")/.."
TALOS=${TALOS:-./target/release/talos}
if [ -z "$UVM_HOME" ] || [ ! -f "$UVM_HOME/src/uvm_pkg.sv" ]; then
  echo "UVM: skipped (UVM_HOME not set or not a UVM checkout)"
  exit 0
fi
OUT=${OUT:-/tmp/talos-uvm}; mkdir -p "$OUT"
pass=0; fail=0; failed=()
# RESULTS=FILE: also append one "PASS name" / "FAIL name" line per test to FILE
rec() { [ -n "$RESULTS" ] && echo "$1 $2" >> "$RESULTS"; return 0; }
for f in tests/uvm/*.sv; do
  n=$(basename "$f" .sv)
  tests=$(sed -n 's,^// uvm-tests: ,,p' "$f" | head -1)
  [ -z "$tests" ] && tests=-
  for t in $tests; do
    if [ "$t" = - ]; then id=$n; targs=; else id=$n.$t; targs=+UVM_TESTNAME=$t; fi
    for mode in int jit; do
      flag=--no-jit; [ $mode = jit ] && flag=--jit
      timeout ${UVM_TIMEOUT:-120} $TALOS run $flag +incdir+"$UVM_HOME/src" -DUVM_NO_DPI "$UVM_HOME/src/uvm_pkg.sv" "$f" $targs 2>&1 \
        | grep -v '^note: ' | sed "s|$UVM_HOME|\$UVM_HOME|g" > "$OUT/$id.$mode"
      if diff -q "tests/uvm/$id.expect" "$OUT/$id.$mode" >/dev/null 2>&1; then pass=$((pass+1)); rec PASS "$id.$mode"; else fail=$((fail+1)); failed+=("$id.$mode"); rec FAIL "$id.$mode"; fi
    done
  done
done
echo "UVM: $pass passed, $fail failed"
for x in "${failed[@]}"; do echo "--- $x"; diff "tests/uvm/${x%.*}.expect" "$OUT/$x" | head -${DIFFN:-10}; done
[ $fail = 0 ]
