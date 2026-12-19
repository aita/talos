# External test suites

Runners for third-party suites. The suites themselves are never vendored
into this repository (they have their own licenses); clone them elsewhere.

## sv-tests (`run_sv_tests.py`)

Runs the [CHIPS Alliance sv-tests](https://github.com/chipsalliance/sv-tests)
suite against Talos. sv-tests is not vendored: clone it yourself (UVM tests
need the `third_party/tests/uvm` submodule):

```sh
git clone --depth 1 https://github.com/chipsalliance/sv-tests /path/to/sv-tests
git -C /path/to/sv-tests submodule update --init --depth 1 third_party/tests/uvm
cargo build --release
python3 tests/ext/run_sv_tests.py /path/to/sv-tests --csv sv_tests_results.csv
# or: SV_TESTS=/path/to/sv-tests python3 tests/ext/run_sv_tests.py
```

Options: `--talos BIN`, `--timeout S` (default 20), `--uvm-timeout S`
(default 60), `--jobs N`, `--filter REGEX`.

Semantics follow the sv-tests Icarus/Verilator runners: `simulation` tests
use `talos run` and their `:assert:` lines are evaluated, `elaboration` /
`parsing` tests use `talos check`, `preprocessing` tests use
`talos preprocess`; `should_fail` tests pass when Talos reports an error.
Timeouts and crashes (panics) are always failures. UVM tests are built with
`-DUVM_NO_DPI`. Tool-specific tests (`:compatible-runners:` without `all`)
and the generated tests (not part of a plain checkout) are skipped and
reported by reason. The summary (totals, per chapter, failure kinds, crashes)
is printed and a per-test CSV is written.

## ivtest

Runs the Icarus Verilog regression suite (`ivtest/`, list
`regress-vvp.list` + `vvp_tests/*.json`) against Talos, mirroring the
semantics of `ivtest/vvp_reg.py`:

```
cargo build --release
git clone --depth 1 https://github.com/steveicarus/iverilog /path/to/iverilog
python3 tests/ext/run_ivtest.py /path/to/iverilog/ivtest -o ivtest.csv
# or: IVTEST=/path/to/iverilog/ivtest python3 tests/ext/run_ivtest.py
```

Options: `--talos BIN` (default `target/release/talos`), `-j N`,
`--filter REGEX`, `--list FILE` (repeatable), `--iverilog` (run real
`iverilog` + `vvp` from `PATH` on the same tests, to validate the runner;
use a build matching the checked-out ivtest, since ivtest master tests
newer features than a released iverilog).

Test types: `normal` passes if stdout equals `gold/<gold>-vvp-stdout.gold`
(a missing gold file means empty output) or, without a gold name, prints a
line that is exactly `PASSED`; `CE` passes if `talos check` exits 1; `EF`
passes on a failing run or a mismatch. Only stdout is compared with gold
files (iverilog's own compiler/vvp diagnostics are worded differently).
Skipped: `NI` tests, tests with VPI sources, `-E` tests, tests with vvp
options other than `+plusargs`. iverilog flags are passed to Talos as
aliases; `-S -u -T* -p*` are dropped.

The CSV has the columns `test,type,flags,result,category,detail`; `result`
is `pass`, `fail`, `timeout`, `crash` (signal or Rust panic) or `skip`;
`category` is a heuristic root-cause bucket for non-passing tests.
Each test runs in a scratch directory with a 20 s timeout.
