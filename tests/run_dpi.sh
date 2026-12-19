#!/bin/bash
# DPI-C tests: each tests/dpi/NAME.sv is run with NAME.c compiled into a
# shared library (cc -shared -fPIC -Icontrib/dpi) and loaded with --sv-lib;
# stdout must match NAME.expect. The prototypes written by --dpi-header must
# compile with the C file (cc -include). Run with FLAGS="--jit" etc.
#
# With VERILATOR=1, every test whose first line does not say "talos-only" is
# also built with Verilator (which defines VERILATOR: the 4-state parts are
# left out) and its output compared with talos run with -DVERILATOR.
# Verilator's "TOP." prefix on hierarchical names is removed before comparing.
cd "$(dirname "$0")/.."
TALOS=${TALOS:-./target/release/talos}
case "$TALOS" in /*) ;; *) TALOS=$(pwd)/$TALOS ;; esac
OUT=${OUT:-/tmp/talos-dpi}; mkdir -p "$OUT"
CC=${CC:-cc}
pass=0; fail=0; failed=()
# TEST_TIMEOUT=S: timeout of each simulator run in seconds (default 20)
# RESULTS=FILE: also append one "PASS name" / "FAIL name" line per test to FILE
# ("NAME (what)" is written as NAME:what)
rec() { [ -n "$RESULTS" ] && echo "$1 $(printf %s "$2" | sed -e 's/ (\(.*\))$/:\1/' -e 's/ /_/g')" >> "$RESULTS"; return 0; }
ok() { pass=$((pass+1)); rec PASS "$1"; }
bad() { fail=$((fail+1)); failed+=("$1"); rec FAIL "$1"; }
for f in tests/dpi/*.sv; do
  n=$(basename "$f" .sv)
  if ! $CC -shared -fPIC -Icontrib/dpi -o "$OUT/$n.so" "tests/dpi/$n.c" 2> "$OUT/$n.cc.err"; then bad "$n (cc)"; continue; fi
  # the generated prototypes agree with the C definitions
  if $TALOS check --dpi-header "$OUT/${n}_dpi.h" "$f" > /dev/null 2>&1 \
     && $CC -fsyntax-only -Icontrib/dpi -include "$OUT/${n}_dpi.h" "tests/dpi/$n.c" 2> "$OUT/$n.hdr.err"; then ok "$n (header)"; else bad "$n (header)"; fi
  (cd "$OUT" && timeout ${TEST_TIMEOUT:-20} $TALOS run $FLAGS "$OLDPWD/$f" --sv-lib "$OUT/$n.so" > "$OUT/$n.out" 2>&1)
  if diff -q "tests/dpi/$n.expect" "$OUT/$n.out" > /dev/null; then ok "$n"; else bad "$n"; fi
  if [ -n "$VERILATOR" ] && ! head -1 "$f" | grep -q talos-only; then
    d="$OUT/vl_$n"; rm -rf "$d"; mkdir -p "$d"
    (cd "$d" && verilator --binary -Wno-fatal -Wno-lint -Wno-style --top-module top "$OLDPWD/$f" "$OLDPWD/tests/dpi/$n.c" -o v > build.log 2>&1 \
       && ./obj_dir/v 2>&1 | grep -v -E '^- .*Verilog \$finish' | sed 's/TOP\.//g' > vl.out)
    (cd "$OUT" && timeout ${TEST_TIMEOUT:-20} $TALOS run $FLAGS -DVERILATOR "$OLDPWD/$f" --sv-lib "$OUT/$n.so" > "$d/talos.out" 2>&1)
    if [ -s "$d/vl.out" ] && diff -q "$d/vl.out" "$d/talos.out" > /dev/null; then ok "$n (verilator)"; else bad "$n (verilator)"; fi
  fi
done
# errors: an import without a C function
cat > "$OUT/missing.sv" <<'SV'
module top;
  import "DPI-C" function int no_such_c_function(input int a);
  initial $display("%0d", no_such_c_function(1));
endmodule
SV
(cd "$OUT" && timeout ${TEST_TIMEOUT:-20} $TALOS run $FLAGS missing.sv > missing.out 2>&1)
if grep -q "no C function no_such_c_function" "$OUT/missing.out"; then ok missing; else bad missing; fi
# library lookup: --sv-root with a bare NAME, libNAME.so, --sv-liblist
# (comment lines), from another directory; same output as --sv-lib PATH
if [ -f "$OUT/names.so" ]; then
  mkdir -p "$OUT/root" && cp "$OUT/names.so" "$OUT/root/libnames2.so"
  printf '# DPI libraries\n\n%s\n' "$OUT/names.so" > "$OUT/libs.txt"
  for how in "--sv-root $OUT/root --sv-lib names2" "-sv_root $OUT/root -sv_lib libnames2.so" "--sv-liblist $OUT/libs.txt"; do
    tag="lookup:${how%% *}"
    (cd / && timeout ${TEST_TIMEOUT:-20} $TALOS run $FLAGS "$OLDPWD/tests/dpi/names.sv" $how > "$OUT/lookup.out" 2>&1)
    if diff -q tests/dpi/names.expect "$OUT/lookup.out" > /dev/null; then ok "$tag"; else bad "$tag"; fi
  done
fi
echo "DPI: $pass passed, $fail failed"
for n in "${failed[@]}"; do
  echo "--- $n"
  b=${n%% *}
  case $n in
    *"(cc)") head -${DIFFN:-12} "$OUT/$b.cc.err" ;;
    *"(header)") head -${DIFFN:-12} "$OUT/$b.hdr.err" ;;
    *"(verilator)") diff "$OUT/vl_$b/vl.out" "$OUT/vl_$b/talos.out" | head -${DIFFN:-12}; tail -3 "$OUT/vl_$b/build.log" ;;
    missing) cat "$OUT/missing.out" ;;
    lookup*) diff tests/dpi/names.expect "$OUT/lookup.out" | head -${DIFFN:-12} ;;
    *) diff "tests/dpi/$b.expect" "$OUT/$b.out" | head -${DIFFN:-12} ;;
  esac
done
[ $fail -eq 0 ]
