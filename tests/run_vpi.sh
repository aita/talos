#!/bin/bash
# VPI tests:
#  1. a C VPI module (tests/vpi/basic_vpi.c: system tasks/functions, handles,
#     iteration, get/put value, callbacks) on tests/vpi/basic.v, compared
#     with vvp running the same module (or tests/vpi/basic.expect), and
#     tests/vpi/more_vpi.c (strengths, ports, named events, tasks and
#     functions, cbForce / cbRelease) on tests/vpi/more.v, compared with
#     tests/vpi/more.expect, tests/vpi/misc_vpi.c (user data, info
#     routines, vpi_mcd_*) on tests/vpi/misc.v, compared with
#     tests/vpi/misc.expect, tests/vpi/props_vpi.c (object properties,
#     vpi_put_value formats) on tests/vpi/props.v, compared with vvp (or
#     tests/vpi/props.expect), and tests/vpi/force_vpi.c (VPI force / release
#     of what compiled code writes) on tests/vpi/force.sv, compared with
#     tests/vpi/force.expect and, but for value-change callbacks (Icarus
#     orders them differently and reports writes of forced variables), vvp;
#     tests/vpi/ext_vpi.c (raw / short / long integer value formats, value
#     arrays, strength writes, forced array elements, refused callbacks) on
#     tests/vpi/ext.sv, compared with tests/vpi/ext.expect;
#     tests/vpi/cls_vpi.c (class variables / objects / properties) on
#     tests/vpi/cls.sv, compared with tests/vpi/cls.expect;
#     tests/vpi/clsx_vpi.c (declared property types, array properties,
#     methods, constraints) on tests/vpi/clsx.sv, with tests/vpi/clsx.expect;
#     tests/vpi/stmt_vpi.c (processes, statements, cbStmt, cbError) on
#     tests/vpi/stmt.sv, compared with tests/vpi/stmt.expect;
#     tests/vpi/glitch_vpi.c (value changes that do not last) on
#     tests/vpi/glitch.sv, compared with tests/vpi/glitch.expect and, but
#     for callbacks on a bit (which Icarus does not support), vvp;
#  2. cocotb tests (tests/vpi/cocotb) on talos (JIT, --no-jit, and with
#     COCOTB_TRUST_INERTIAL_WRITES=1) and on Icarus: all must pass with the
#     same simulated times.
# Modes run: JIT (the default), --no-jit, --two-state (C tests).
cd "$(dirname "$0")/.."
ROOT=$(pwd)
TALOS=${TALOS:-$ROOT/target/release/talos}
case "$TALOS" in /*) ;; *) TALOS=$ROOT/$TALOS ;; esac
OUT=${OUT:-/tmp/talos-vpi}; mkdir -p "$OUT"
pass=0; fail=0; skip=0; failed=()
# TEST_TIMEOUT=S: timeout of each simulator run in seconds (default 20)
# RESULTS=FILE: also append one "PASS name" / "FAIL name" line per test to FILE
# ("NAME (what)" is written as NAME:what)
rec() { [ -n "$RESULTS" ] && echo "$1 $(printf %s "$2" | sed -e 's/ (\(.*\))$/:\1/' -e 's/ /_/g')" >> "$RESULTS"; return 0; }
ok() { pass=$((pass+1)); rec PASS "$1"; }
bad() { fail=$((fail+1)); failed+=("$1"); rec FAIL "$1"; }

# ---------------------------------------------------------------- C module
inc=${VPI_INCLUDE:-}
for d in /usr/include/iverilog /usr/local/include/iverilog; do
  [ -z "$inc" ] && [ -f "$d/vpi_user.h" ] && inc=$d
done
if [ -z "$inc" ]; then
  echo "C VPI test skipped: no vpi_user.h (set VPI_INCLUDE)"; skip=$((skip+1))
else
  cc -shared -fPIC -I"$inc" -o "$OUT/basic.vpi" tests/vpi/basic_vpi.c || bad "cc basic_vpi.c"
  if command -v vvp >/dev/null && iverilog -o "$OUT/basic.vvp" tests/vpi/basic.v 2>/dev/null; then
    (cd "$OUT" && timeout ${TEST_TIMEOUT:-20} vvp -M"$OUT" -mbasic basic.vvp 2>&1) | grep -v -E '\$finish called' > "$OUT/basic.ref"
  else
    cp tests/vpi/basic.expect "$OUT/basic.ref"
  fi
  for mode in "" "--no-jit" "--two-state"; do
    tag=basic${mode// /}
    timeout ${TEST_TIMEOUT:-20} "$TALOS" run $mode -M "$OUT" -m basic tests/vpi/basic.v > "$OUT/$tag.out" 2>&1
    if diff -q "$OUT/basic.ref" "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # strengths, ports, named events, tasks / functions, cbForce / cbRelease
  # (partly beyond Icarus: compared with tests/vpi/more.expect)
  cc -shared -fPIC -I"$inc" -o "$OUT/more.vpi" tests/vpi/more_vpi.c || bad "cc more_vpi.c"
  for mode in "" "--no-jit" "--two-state"; do
    tag=more${mode// /}
    timeout ${TEST_TIMEOUT:-20} "$TALOS" run $mode -M "$OUT" -m more tests/vpi/more.v > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/more.expect "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # user data, systf / callback info, vpi_remove_cb, multi-index handles,
  # vpi_compare_objects, vpi_chk_error, vpi_get64, vpi_mcd_* files
  # (beyond Icarus: compared with tests/vpi/misc.expect)
  cc -shared -fPIC -I"$inc" -o "$OUT/misc.vpi" tests/vpi/misc_vpi.c || bad "cc misc_vpi.c"
  for mode in "" "--no-jit" "--two-state"; do
    tag=misc${mode// /}
    timeout ${TEST_TIMEOUT:-20} "$TALOS" run $mode -M "$OUT" -m misc tests/vpi/misc.v > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/misc.expect "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # object properties, vpi_put_value in each string format: compared with
  # vvp (or tests/vpi/props.expect); not in --two-state, where x / z put
  # by the module read back as 0
  cc -shared -fPIC -I"$inc" -o "$OUT/props.vpi" tests/vpi/props_vpi.c || bad "cc props_vpi.c"
  if command -v vvp >/dev/null && iverilog -o "$OUT/props.vvp" tests/vpi/props.v 2>/dev/null; then
    (cd "$OUT" && timeout ${TEST_TIMEOUT:-20} vvp -M"$OUT" -mprops props.vvp 2>&1) > "$OUT/props.ref"
  else
    cp tests/vpi/props.expect "$OUT/props.ref"
  fi
  for mode in "" "--no-jit"; do
    tag=props${mode// /}
    timeout ${TEST_TIMEOUT:-20} "$TALOS" run $mode -M "$OUT" -m props tests/vpi/props.v > "$OUT/$tag.out" 2>&1
    if diff -q "$OUT/props.ref" "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # VPI force / release of variables and nets compiled code writes
  # (TALOS_JIT_LAZY=0: compiled at once, so that the force also comes while
  # compiled code runs)
  cc -shared -fPIC -I"$inc" -o "$OUT/force.vpi" tests/vpi/force_vpi.c || bad "cc force_vpi.c"
  nochange() { grep -v ' change ' "$1"; }
  if command -v vvp >/dev/null && iverilog -g2012 -o "$OUT/force.vvp" tests/vpi/force.sv 2>/dev/null; then
    (cd "$OUT" && timeout ${TEST_TIMEOUT:-20} vvp -M"$OUT" -mforce force.vvp 2>&1) | grep -v -E '\$finish called' > "$OUT/force.vvp.out"
    nochange "$OUT/force.vvp.out" > "$OUT/force.ref"
  else
    nochange tests/vpi/force.expect > "$OUT/force.ref"
  fi
  for mode in "" "--no-jit" "--two-state" "lazy0" "lazy0 --two-state"; do
    tag=force${mode// /}
    lazy=; [ "${mode#lazy0}" != "$mode" ] && lazy=TALOS_JIT_LAZY=0
    env $lazy timeout ${TEST_TIMEOUT:-20} "$TALOS" run ${mode#lazy0} -M "$OUT" -m force tests/vpi/force.sv > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/force.expect "$OUT/$tag.out" >/dev/null && nochange "$OUT/$tag.out" | diff -q "$OUT/force.ref" - >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # value formats beyond Icarus (short / long integers, raw vectors, value
  # arrays), strength writes, forced array elements, refused callbacks and
  # vpiReset: compared with tests/vpi/ext.expect; not in --two-state (x / z)
  cc -shared -fPIC -I"$inc" -o "$OUT/ext.vpi" tests/vpi/ext_vpi.c || bad "cc ext_vpi.c"
  for mode in "" "--no-jit" "lazy0"; do
    tag=ext${mode// /}
    lazy=; [ "$mode" = lazy0 ] && lazy=TALOS_JIT_LAZY=0
    env $lazy timeout ${TEST_TIMEOUT:-20} "$TALOS" run ${mode#lazy0} -M "$OUT" -m ext tests/vpi/ext.sv > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/ext.expect "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # class variables, class objects, their properties and class definitions
  # (beyond Icarus: compared with tests/vpi/cls.expect)
  cc -shared -fPIC -I"$inc" -o "$OUT/cls.vpi" tests/vpi/cls_vpi.c || bad "cc cls_vpi.c"
  for mode in "" "--no-jit" "--two-state"; do
    tag=cls${mode// /}
    timeout ${TEST_TIMEOUT:-20} "$TALOS" run $mode -M "$OUT" -m cls tests/vpi/cls.sv > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/cls.expect "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # processes and statements, statement callbacks (also in processes the
  # JIT would compile), cbError (compared with tests/vpi/stmt.expect)
  cc -shared -fPIC -I"$inc" -o "$OUT/stmt.vpi" tests/vpi/stmt_vpi.c || bad "cc stmt_vpi.c"
  for mode in "" "--no-jit" "--two-state" "lazy0"; do
    tag=stmt${mode// /}
    lazy=; [ "$mode" = lazy0 ] && lazy=TALOS_JIT_LAZY=0
    env $lazy timeout ${TEST_TIMEOUT:-20} "$TALOS" run ${mode#lazy0} -M "$OUT" -m stmt tests/vpi/stmt.sv > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/stmt.expect "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # each value change of a variable written more than once in one process
  # step (also in compiled code), with its value; compared with
  # tests/vpi/glitch.expect and, but for the bit callback, vvp
  cc -shared -fPIC -I"$inc" -o "$OUT/glitch.vpi" tests/vpi/glitch_vpi.c || bad "cc glitch_vpi.c"
  nobit() { grep -v -F '.v[0]:' "$1"; }
  if command -v vvp >/dev/null && iverilog -g2012 -o "$OUT/glitch.vvp" tests/vpi/glitch.sv 2>/dev/null; then
    (cd "$OUT" && timeout ${TEST_TIMEOUT:-20} vvp -M"$OUT" -mglitch glitch.vvp 2>/dev/null) | grep -v -E '\$finish called' > "$OUT/glitch.ref"
  else
    nobit tests/vpi/glitch.expect > "$OUT/glitch.ref"
  fi
  for mode in "" "--no-jit" "--two-state" "lazy0"; do
    tag=glitch${mode// /}
    lazy=; [ "$mode" = lazy0 ] && lazy=TALOS_JIT_LAZY=0
    env $lazy timeout ${TEST_TIMEOUT:-20} "$TALOS" run ${mode#lazy0} -M "$OUT" -m glitch tests/vpi/glitch.sv > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/glitch.expect "$OUT/$tag.out" >/dev/null && nobit "$OUT/$tag.out" | diff -q "$OUT/glitch.ref" - >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
  # declared types of class properties, array properties and their
  # elements, methods and constraints (compared with tests/vpi/clsx.expect)
  cc -shared -fPIC -I"$inc" -o "$OUT/clsx.vpi" tests/vpi/clsx_vpi.c || bad "cc clsx_vpi.c"
  for mode in "" "--no-jit" "--two-state"; do
    tag=clsx${mode// /}
    timeout ${TEST_TIMEOUT:-20} "$TALOS" run $mode -M "$OUT" -m clsx tests/vpi/clsx.sv > "$OUT/$tag.out" 2>&1
    if diff -q tests/vpi/clsx.expect "$OUT/$tag.out" >/dev/null; then ok "$tag"; else bad "$tag"; fi
  done
fi

# ---------------------------------------------------------------- cocotb
PY=${PYTHON:-python3}
if ! $PY -c "import cocotb, cocotb_tools" 2>/dev/null; then
  echo "cocotb tests skipped: cocotb is not installed (pip install cocotb)"; skip=$((skip+1))
else
  LIB=$($PY -m cocotb_tools.config --lib-name-path vpi icarus)
  LIBPY=$($PY -m cocotb_tools.config --libpython)
  export GPI_USERS="$LIBPY;$($PY -m cocotb_tools.config --pygpi-entry-point)"
  export PYGPI_PYTHON_BIN=$($PY -m cocotb_tools.config --python-bin)
  export PYTHONPATH="$ROOT/tests/vpi/cocotb${PYTHONPATH:+:$PYTHONPATH}"
  export COCOTB_TOPLEVEL=dut TOPLEVEL_LANG=verilog
  export COCOTB_TEST_MODULES=test_dut,test_more,test_force
  # summary rows: test name, status, simulated time
  rows() { grep -E '^ +\*\* test_' "$1" | awk '{print $2, $3, $4}'; }
  run_cocotb() { # tag, command...
    local tag=$1; shift
    (cd "$OUT" && COCOTB_RESULTS_FILE="$OUT/$tag.xml" timeout 120 "$@" > "$OUT/$tag.log" 2>&1)
    rows "$OUT/$tag.log" > "$OUT/$tag.rows"
  }
  ref=
  if command -v iverilog >/dev/null; then
    iverilog -g2012 -s dut -o "$OUT/dut.vvp" tests/vpi/cocotb/dut.sv && run_cocotb icarus vvp -m "$LIB" "$OUT/dut.vvp" && ref="$OUT/icarus.rows"
    [ -s "$ref" ] || ref=
  fi
  for mode in "" "--no-jit"; do
    for trust in 0 1; do
      tag=cocotb${mode// /}-trust$trust
      COCOTB_TRUST_INERTIAL_WRITES=$trust run_cocotb $tag "$TALOS" run $mode -s dut --vpi "$LIB" "$ROOT/tests/vpi/cocotb/dut.sv"
      n=$(wc -l < "$OUT/$tag.rows")
      if [ "$n" -ge 9 ] && ! grep -qv ' PASS ' "$OUT/$tag.rows" && { [ -z "$ref" ] || diff -q "$ref" "$OUT/$tag.rows" >/dev/null; }; then ok "$tag"; else bad "$tag"; fi
    done
  done
fi

echo "VPI: $pass passed, $fail failed, $skip skipped"
for n in "${failed[@]}"; do
  echo "--- $n"
  case $n in
    basic*) diff "$OUT/basic.ref" "$OUT/$n.out" | head -${DIFFN:-10} ;;
    more*) diff tests/vpi/more.expect "$OUT/$n.out" | head -${DIFFN:-10} ;;
    props*) diff "$OUT/props.ref" "$OUT/$n.out" | head -${DIFFN:-10} ;;
    misc*) diff tests/vpi/misc.expect "$OUT/$n.out" | head -${DIFFN:-10} ;;
    glitch*) { diff tests/vpi/glitch.expect "$OUT/$n.out"; nobit "$OUT/$n.out" | diff "$OUT/glitch.ref" -; } | head -${DIFFN:-10} ;;
    stmt*) diff tests/vpi/stmt.expect "$OUT/$n.out" | head -${DIFFN:-10} ;;
    clsx*) diff tests/vpi/clsx.expect "$OUT/$n.out" | head -${DIFFN:-10} ;;
    cls*) diff tests/vpi/cls.expect "$OUT/$n.out" | head -${DIFFN:-10} ;;
    ext*) diff tests/vpi/ext.expect "$OUT/$n.out" | head -${DIFFN:-10} ;;
    force*) { diff tests/vpi/force.expect "$OUT/$n.out"; nochange "$OUT/$n.out" | diff "$OUT/force.ref" -; } | head -${DIFFN:-10} ;;
    cocotb*) { [ -n "$ref" ] && diff "$ref" "$OUT/$n.rows"; tail -5 "$OUT/$n.log"; } | head -${DIFFN:-20} ;;
  esac
done
[ $fail -eq 0 ]
