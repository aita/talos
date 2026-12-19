#!/bin/bash
# UVM testbenches (tests/uvm/*.sv) run with the Accellera UVM library against
# their expected output (tests/uvm/NAME.expect, or NAME.TEST.expect for each
# test named in a `// uvm-tests: T1 T2 ...` line, run with +UVM_TESTNAME=T).
# The library is not part of this repository: set UVM_HOME to a checkout of
# https://github.com/accellera-official/uvm-core (2020.3.1); without it the
# tests are skipped. Paths below UVM_HOME are printed as $UVM_HOME.
# Tests are built with -DUVM_NO_DPI, except those with a `// uvm-dpi` line:
# they run with UVM's own DPI-C code (talos --uvm-dpi, which compiles it with
# the C++ compiler, ${CXX:-c++}; skipped without one). A `// uvm-args: ...`
# line gives more command-line arguments.
cd "$(dirname "$0")/.."
TALOS=${TALOS:-./target/release/talos}
if [ -z "$UVM_HOME" ] || [ ! -f "$UVM_HOME/src/uvm_pkg.sv" ]; then
  echo "UVM: skipped (UVM_HOME not set or not a UVM checkout)"
  exit 0
fi
OUT=${OUT:-/tmp/talos-uvm}; mkdir -p "$OUT"
pass=0; fail=0; skip=0; failed=()
cxx=${CXX:-c++}
have_cxx=0; command -v "$cxx" >/dev/null 2>&1 && have_cxx=1
# the library built by --uvm-dpi is kept with the outputs
export TALOS_CACHE_DIR=$OUT/cache
# RESULTS=FILE: also append one "PASS name" / "FAIL name" line per test to FILE
rec() { [ -n "$RESULTS" ] && echo "$1 $2" >> "$RESULTS"; return 0; }
for f in tests/uvm/*.sv; do
  n=$(basename "$f" .sv)
  tests=$(sed -n 's,^// uvm-tests: ,,p' "$f" | head -1)
  [ -z "$tests" ] && tests=-
  args=$(sed -n 's,^// uvm-args: ,,p' "$f" | head -1)
  dpi=-DUVM_NO_DPI
  if grep -q '^// uvm-dpi$' "$f"; then
    if [ $have_cxx = 0 ]; then
      for t in $tests; do skip=$((skip+2)); done
      echo "UVM DPI test $n skipped (no C++ compiler $cxx)"
      continue
    fi
    dpi=--uvm-dpi
  fi
  for t in $tests; do
    if [ "$t" = - ]; then id=$n; targs=; else id=$n.$t; targs=+UVM_TESTNAME=$t; fi
    for mode in int jit; do
      flag=--no-jit; [ $mode = jit ] && flag=--jit
      timeout ${UVM_TIMEOUT:-120} $TALOS run $flag +incdir+"$UVM_HOME/src" $dpi "$UVM_HOME/src/uvm_pkg.sv" "$f" $targs $args 2>&1 \
        | grep -v '^note: ' | sed "s|$UVM_HOME|\$UVM_HOME|g" > "$OUT/$id.$mode"
      if diff -q "tests/uvm/$id.expect" "$OUT/$id.$mode" >/dev/null 2>&1; then pass=$((pass+1)); rec PASS "$id.$mode"; else fail=$((fail+1)); failed+=("$id.$mode"); rec FAIL "$id.$mode"; fi
    done
  done
done
echo "UVM: $pass passed, $fail failed, $skip skipped"
for x in "${failed[@]}"; do echo "--- $x"; diff "tests/uvm/${x%.*}.expect" "$OUT/$x" | head -${DIFFN:-10}; done
[ $fail = 0 ]
