#!/bin/bash
# E2: iverilog-compatibility features (timescale, nets, gates, defparam, force); compares talos stdout with iverilog -g2012 / vvp on every tests/e2/*.sv
cd "$(dirname "$0")/.."
TALOS=${TALOS:-./target/release/talos}
OUT=${OUT:-/tmp/talos-e2}; mkdir -p "$OUT"
# the tests write files under tests/e2: run in a private copy of it, so that
# suites running at the same time (e2, e2-interp ...) do not share them
TALOS=$(realpath "$TALOS"); OUT=$(realpath "$OUT"); [ -n "$RESULTS" ] && RESULTS=$(realpath "$RESULTS")
W=$OUT/cwd; rm -rf "$W"; mkdir -p "$W/tests"; cp -r tests/e2 "$W/tests/"; cd "$W" || exit 1
pass=0; fail=0; failed=()
# TEST_TIMEOUT=S: timeout of each simulator run in seconds (default 20)
# RESULTS=FILE: also append one "PASS name" / "FAIL name" line per test to FILE
rec() { [ -n "$RESULTS" ] && echo "$1 $2" >> "$RESULTS"; return 0; }
for f in tests/e2/*.sv; do
  n=$(basename "$f" .sv)
  # NAME.args: extra command-line options given to both simulators
  args=; [ -f "tests/e2/$n.args" ] && args=$(cat "tests/e2/$n.args")
  rm -f "$OUT/$n.ref"
  if [ -f "tests/e2/$n.expect" ]; then cp "tests/e2/$n.expect" "$OUT/$n.ref"; else
  iverilog -g2012 $args -o "$OUT/$n.vvp" "$f" 2>"$OUT/$n.ivl.err" && timeout ${TEST_TIMEOUT:-20} vvp -n "$OUT/$n.vvp" 2>&1 | grep -v -E '\$finish called|^VCD info' > "$OUT/$n.ref"; fi
  timeout ${TEST_TIMEOUT:-20} $TALOS run $FLAGS $args "$f" > "$OUT/$n.out" 2>&1
  if diff -q "$OUT/$n.ref" "$OUT/$n.out" >/dev/null; then pass=$((pass+1)); rec PASS "$n"; else fail=$((fail+1)); failed+=("$n"); rec FAIL "$n"; fi
done
echo "E2: $pass passed, $fail failed"
for n in "${failed[@]}"; do echo "--- $n"; diff "$OUT/$n.ref" "$OUT/$n.out" | head -${DIFFN:-12}; done
[ $fail -eq 0 ]
