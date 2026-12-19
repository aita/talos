#!/bin/bash
# SystemVerilog feature tests: talos (--no-jit and the JIT) against iverilog
# (or tests/sv/NAME.expect where iverilog lacks the feature).
cd "$(dirname "$0")/.."
TALOS=${TALOS:-./target/release/talos}
OUT=${OUT:-/tmp/talos-sv}; mkdir -p "$OUT"
pass=0; fail=0; failed=()
# TEST_TIMEOUT=S: timeout of each simulator run in seconds (default 20)
# RESULTS=FILE: also append one "PASS name" / "FAIL name" line per test to FILE
rec() { [ -n "$RESULTS" ] && echo "$1 $2" >> "$RESULTS"; return 0; }
for f in tests/sv/*.sv; do
  n=$(basename "$f" .sv)
  if [ -f "tests/sv/$n.expect" ]; then cp "tests/sv/$n.expect" "$OUT/$n.ref"; else
    iverilog -g2012 -o "$OUT/$n.vvp" "$f" 2>"$OUT/$n.ivl.err" && timeout ${TEST_TIMEOUT:-20} vvp -n "$OUT/$n.vvp" 2>&1 | grep -v -E '\$finish called|^VCD info' > "$OUT/$n.ref" || echo "(iverilog failed)" > "$OUT/$n.ref"; fi
  # extra options: a `// talos-flags: ...` line in the test
  extra=$(sed -n 's,^// talos-flags: ,,p' "$f" | head -1)
  for mode in int jit; do
    flag=--no-jit; [ $mode = jit ] && flag=--jit
    timeout ${TEST_TIMEOUT:-20} $TALOS run $flag $extra "$f" > "$OUT/$n.$mode" 2>&1
    if diff -q "$OUT/$n.ref" "$OUT/$n.$mode" >/dev/null; then pass=$((pass+1)); rec PASS "$n.$mode"; else fail=$((fail+1)); failed+=("$n.$mode"); rec FAIL "$n.$mode"; fi
  done
done
echo "SV: $pass passed, $fail failed"
for n in "${failed[@]}"; do echo "--- $n"; diff "$OUT/${n%.*}.ref" "$OUT/$n" | head -${DIFFN:-10}; done
[ $fail -eq 0 ]
