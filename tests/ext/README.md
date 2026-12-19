# External test suites

Runners for third-party suites, as xtask commands (Rust, code in
`xtask/src/cmd/sv_tests/` and `xtask/src/cmd/ivtest/`). The suites
themselves are never vendored into this repository (they have their own
licenses); clone them elsewhere. `tests/regress.sh ext` runs both and
checks the results against `tests/expected/sv-tests.txt` and
`tests/expected/ivtest.txt`.

## sv-tests (`cargo xtask sv-tests`)

Runs the [CHIPS Alliance sv-tests](https://github.com/chipsalliance/sv-tests)
suite against Talos. sv-tests is not vendored: clone it yourself (UVM tests
need the `third_party/tests/uvm` submodule):

```sh
git clone --depth 1 https://github.com/chipsalliance/sv-tests /path/to/sv-tests
git -C /path/to/sv-tests submodule update --init --depth 1 third_party/tests/uvm
cargo build --release
cargo xtask sv-tests /path/to/sv-tests --csv sv_tests_results.csv
# or: SV_TESTS=/path/to/sv-tests cargo xtask sv-tests
```

Options: `--talos BIN`, `--csv FILE` (also `-o`), `--timeout S` (default
20), `--uvm-timeout S` (default 60), `-j`/`--jobs N`, `--tests-dir D`,
`--filter REGEX` (on the test path; Python `re.search` syntax: literals,
`.`, classes, `\d \w \s`, anchors, groups, `|`, quantifiers).

Semantics follow the sv-tests Icarus/Verilator runners: `simulation` tests
use `talos run` and their `:assert:` lines are evaluated, `elaboration` /
`parsing` tests use `talos check`, `preprocessing` tests use
`talos preprocess`; `should_fail` tests pass when Talos reports an error.
The `:assert:` expressions are Python expressions in sv-tests (evaluated
with `eval()` by its log parser); the runner evaluates the subset they use
(literals, `and`/`or`/`not`, comparisons, `in`, arithmetic) with Python
semantics, and anything else counts as a failed assertion, as an exception
does in sv-tests.
Timeouts and crashes (panics) are always failures. UVM tests are built with
`-DUVM_NO_DPI`. Tool-specific tests (`:compatible-runners:` without `all`)
and the generated tests (not part of a plain checkout) are skipped and
reported by reason. The summary (totals, per chapter, failure kinds, crashes)
is printed and a per-test CSV is written.

## ivtest (`cargo xtask ivtest`)

Runs the Icarus Verilog regression suite (`ivtest/`, list
`regress-vvp.list` + `vvp_tests/*.json`) against Talos, mirroring the
semantics of `ivtest/vvp_reg.py`:

```
cargo build --release
git clone --depth 1 https://github.com/steveicarus/iverilog /path/to/iverilog
cargo xtask ivtest /path/to/iverilog/ivtest -o ivtest.csv
# or: IVTEST=/path/to/iverilog/ivtest cargo xtask ivtest
```

Options: `--talos BIN` (default `$TALOS` or `target/release/talos`),
`-o`/`--csv FILE`, `-j N`, `--timeout S` (default 20), `--filter REGEX`
(on the test name, as for sv-tests), `--list FILE` (repeatable), `--iverilog` (run real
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
aliases; `-S -u -T* -p*` are dropped. As iverilog ignores specify blocks
without `-gspecify`, every test runs with `--no-specify` unless its flags
include `-gspecify`.

The CSV has the columns `test,type,flags,result,category,detail`; `result`
is `pass`, `fail`, `timeout`, `crash` (signal or Rust panic) or `skip`;
`category` is a heuristic root-cause bucket for non-passing tests.
Each test runs in a scratch directory with a 20 s timeout (`--timeout`).

## Known failures

`tests/expected/sv-tests.txt` and `tests/expected/ivtest.txt` list every test
that fails today with a reason, grouped by category. `tests/regress.sh ext`
exits non-zero on a failure that is not listed (a regression) and reports
listed tests that now pass as `xpass` (remove their lines). Counts are for
sv-tests (1028 tests, 1027 pass) and ivtest master (1539 run, 1345 pass,
303 skipped):

| category | sv-tests | ivtest |
|---|---:|---:|
| Not implemented in Talos | 0 | 0 |
| Known Talos bug | 0 | 0 |
| Invalid code accepted: compile-time check missing in Talos | 0 | 0 |
| Test expectation unsatisfiable or contradicts the LRM | 1 | 0 |
| iverilog-specific behaviour or diagnostics (not required by IEEE 1800-2017) | 0 | 160 |
| SDF annotation, INTERCONNECT and specify/timing checks | 0 | 8 |
| Verilog-AMS and iverilog extensions | 0 | 26 |
| **total** | 1 | 194 |

The categories are root-cause buckets: *not implemented* (a named feature),
*known bug* (wrong result, see the reason), *compile-time check missing*
(`should_fail`/`CE` tests whose error Talos does not report), *iverilog-specific*
(output text, `sorry` rejections or extensions that IEEE 1800-2017 does not
require), SDF/specify tests and Verilog-AMS tests.
