#!/bin/bash
# Functional coverage database flow: two runs save databases (--coverage-db
# and $set_coverage_db_name), `talos cov merge` merges them, a third run
# loads the result with $load_coverage_db, `talos cov report` prints it.
# Expected: each run covers 1 of 4 bins (25%), the merged database 2 of 4.
cd "$(dirname "$0")/.."
T=${TALOS:-./target/release/talos}
case "$T" in /*) ;; *) T=$PWD/$T ;; esac
OUT=${OUT:-/tmp/talos-covdb}; mkdir -p "$OUT"; cd "$OUT" && rm -f *.db
{
  $T run $FLAGS $OLDPWD/tests/covdb/run.sv +A=1 --coverage-db r1.db
  $T run $FLAGS $OLDPWD/tests/covdb/run.sv +A=2
  $T cov merge r1.db set.db -o m.db
  $T run $FLAGS $OLDPWD/tests/covdb/load.sv
  $T cov report m.db
} > out.txt 2>&1
cat > ref.txt <<'REF'
25.00
25.00
50.00
=== functional coverage report (database) ===
covergroup cg: 50.00% (instance: top.c)
  coverpoint cp: 50.00% (2/4 bins covered)
    bin auto[0]      0  (uncovered)
    bin auto[1]      1
    bin auto[2]      1
    bin auto[3]      0  (uncovered)
total coverage: 50.00%
REF
if diff ref.txt out.txt; then echo "COVDB: passed"; else echo "COVDB: failed"; exit 1; fi
