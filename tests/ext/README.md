# External test suites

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
