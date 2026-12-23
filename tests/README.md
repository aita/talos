# Tests

One entry point runs every suite, classifies each test result against the
expected-failure lists and exits non-zero on anything unexpected:

```sh
tests/regress.sh                 # = cargo xtask regress quick
tests/regress.sh full -j 4       # 4 suites at a time
tests/regress.sh full --only e2,sv
tests/regress.sh ext             # needs SV_TESTS and/or IVTEST
tests/regress.sh --list          # suites, tiers, expected-failure files
```

`tests/regress.sh` is a one-line wrapper around `cargo xtask regress`
(`.cargo/config.toml` defines the alias; the code is in `xtask/`, a
workspace member that uses only the Rust standard library and is not built
by a plain `cargo build` at the root). The individual scripts below still
work on their own. The helper tools are xtask commands too: `cargo xtask
sv-tests` / `ivtest` (the external-suite runners), `vcd-cmp` (used by
`run_fst.sh`) and `mips asm|golden|mkhex` (used by `examples/mips`); the
scripts build xtask on first use unless `XTASK` names a built xtask binary
(`cargo xtask regress` sets it).

## Tiers and suites

Every run first does `cargo build --release --workspace` and fails on any
compiler or cargo warning (`--no-build` skips this step).

| tier    | suites |
|---------|--------|
| `quick` (default) | `cargo-test`, `cli`, `e1`, `e1-interp`, `e2`, `e2-interp`, `dpi`, `dpi-interp`, `sv` |
| `full`  | quick + `e1-two-state`, `e2-two-state`, `dpi-two-state`, `vpi`, `fst`, `covdb`, `uvm`, `mips`, `fuzz-jit`, `fuzz-ref` |
| `ext`   | `sv-tests`, `ivtest` |
| `all`   | full + ext |

| suite | runs | needs |
|-------|------|-------|
| `cargo-test` | `cargo test --release` (tests/cli.rs and unit tests) | - |
| `cli` | `tests/cli.sh`: commands, options, error messages, exit codes | - |
| `e1`, `e1-interp`, `e1-two-state` | `tests/run_e1.sh` with `FLAGS` = none (the default engine, the JIT), `--no-jit`, `--two-state` | iverilog, vvp |
| `e2`, `e2-interp`, `e2-two-state` | `tests/run_e2.sh`, same modes | iverilog, vvp |
| `dpi`, `dpi-interp`, `dpi-two-state` | `tests/run_dpi.sh`, same modes | cc |
| `sv` | `tests/run_sv.sh`: `--no-jit` and `--jit` | iverilog, vvp |
| `vpi` | `tests/run_vpi.sh`: C VPI modules, cocotb | cc; vpi_user.h (iverilog dev files) and cocotb, else those parts are skipped (noted) |
| `fst` | `tests/run_fst.sh`: FST vs VCD dumps (`cargo xtask vcd-cmp`) | fst2vcd (GTKWave) |
| `covdb` | `tests/run_cov_db.sh`: coverage database save/merge/load/report | - |
| `uvm` | `tests/run_uvm.sh` | `UVM_HOME` (uvm-core 2020.3.1 checkout); C++ compiler for the `// uvm-dpi` tests, else they are skipped (noted) |
| `mips` | `examples/mips/run.sh` (default engine; tools: `cargo xtask mips`) | iverilog, vvp, clang, ld.lld, llvm-objdump, cc; Verilator optional |
| `fuzz-jit` | `cargo xtask fuzz-jit`, seeds 1..1000, JIT vs interpreter | - |
| `fuzz-ref` | `cargo xtask fuzz-ref`, seeds 0..499, iverilog vs talos (4-state and 2-state designs) | iverilog, vvp |
| `sv-tests` | `cargo xtask sv-tests` | sv-tests checkout (`SV_TESTS` or `--sv-tests`) |
| `ivtest` | `cargo xtask ivtest` | ivtest directory (`IVTEST` or `--ivtest`) |

A suite whose tools or inputs are missing is reported as `skipped` with the
missing items named; that does not fail the run. The fuzzers use fixed seed
ranges, so a run is reproducible; run them directly for other seeds (see
[Fuzzers](#fuzzers)). See [ext/README.md](ext/README.md) for the external
suites.

Options: `--only A,B` (a name also selects its mode variants in the tier:
`--only e2` in `full` runs `e2`, `e2-interp`, `e2-two-state`), `-j N` (suites
in parallel; the external runners always use all CPUs), `--timeout S`
(each simulator run in the E1/E2/SV/DPI/VPI scripts, `TEST_TIMEOUT`;
default 20 s, 60 s with `-j` above 1, since parallel suites slow single runs
down), `--json FILE`,
`--keep` (keep the work directory), `-v` (print each suite's output),
`--talos BIN`, `--uvm-home D`, `--sv-tests D`, `--ivtest D`.

## Continuous integration

`.github/workflows/ci.yml` runs `quick` on every push and on pull requests
from forks; `nightly.yml` runs `full` once a day on the default branch (or by
hand: Actions, Nightly, "Run workflow"), with UVM, cocotb and Verilator. Both
fail also if a suite, or a part of one, was skipped
(`.github/check-skips.sh`). The external suites (`ext`) are not run there.

## Results

Each suite runs in its own temporary directory (its `OUT`, `TMPDIR`, log),
removed at the end unless `--keep` is given. Each test is classified:

- **pass**
- **fail**: failed and not in the expected-failure list; fails the run
- **xfail**: failed and listed in the expected-failure list
- **xpass**: listed as expected to fail but passed (newly passing); reported
  with a suggestion to remove the line, does not fail the run
- **skip**: parts the suite skipped (missing optional tools, sv-tests and
  ivtest tests the runners do not apply)

The run exits 1 on an unexpected failure, a build warning or a failed
build; 2 on a usage error; 0 otherwise. The final table lists the counts
per suite and the unexpected failures with the first lines of their diff;
`--json FILE` writes the same (all counts, and for each unexpected failure
its name and first diff lines).

Per-test results come from the scripts: with `RESULTS=FILE` in the
environment, `run_e1.sh`, `run_e2.sh`, `run_sv.sh`, `run_dpi.sh`,
`run_vpi.sh`, `run_uvm.sh` and `run_fst.sh` append one `PASS name` or
`FAIL name` line per test to FILE (their normal output is unchanged). Test
names: E1/E2/FST `NAME`; SV `NAME.int`, `NAME.jit`; UVM `NAME.mode` or
`NAME.TEST.mode`; DPI `NAME`, `NAME:header`, `NAME:cc`, `NAME:verilator`,
`missing`; VPI the tags of `run_vpi.sh` (`basic`, `basic--no-jit`, ...,
`forcelazy0--two-state`, `cocotb--no-jit-trust1`); sv-tests and ivtest the
`test` column of their CSV.

## Expected failures

`tests/expected/SUITE.txt` lists the tests of a suite that are known to
fail; the `--two-state` suites use `two-state-e1.txt`,
`two-state-e2.txt` and `two-state-dpi.txt`, the external suites
`sv-tests.txt` and `ivtest.txt` (`--list` shows the file of each suite).
One test per line, a reason after `#`; blank lines and `#` lines are
comments:

```
# x-dependent tests
xz_logic         # x/z operands of logic operators print 0 in 2-state
memory_rw_clock  # reads an unwritten memory word
```

Matching is by exact test name. When a listed test passes, the run says so
(remove the line); a listed test that did not run at all is reported as a
stale entry. A list containing the line `# status: placeholder` has not
been filled in yet: the suite's failures are reported as informational and
do not affect the exit status (the same holds for an external suite without
a list). `sv-tests.txt` and `ivtest.txt` are placeholders for now.

## Adding tests

- **E1** (`tests/e1/NAME.sv`): plain Verilog. The reference is the output of
  `iverilog -g2012` + `vvp -n` (without `$finish called` / `VCD info`
  lines), or `tests/e1/NAME.expect` if it exists (for behaviour iverilog
  gets wrong or lacks). Talos's stdout and stderr together must equal it;
  20 s timeout.
- **E2** (`tests/e2/NAME.sv`): iverilog-compatibility features, same rules
  as E1; `tests/e2/NAME.args` holds extra command-line options given to both
  iverilog and talos (e.g. `-y lib`, `-f NAME.f`, `-g2005`).
- **SV** (`tests/sv/NAME.sv`): SystemVerilog features, run in the
  interpreter (`--no-jit`) and with `--jit`. Reference: `tests/sv/NAME.expect`, else
  iverilog. Extra talos options: a `// talos-flags: ...` line in the test.
- **DPI** (`tests/dpi/NAME.sv` + `NAME.c` + `NAME.expect`): the C file is
  built into a shared library (`cc -shared -fPIC -Icontrib/dpi`) and loaded
  with `--sv-lib`; the prototypes from `talos check --dpi-header` must
  compile with the C file; stdout must equal `NAME.expect`. With
  `VERILATOR=1` the test is also compared with Verilator unless its first
  line says `talos-only`.
- **UVM** (`tests/uvm/NAME.sv`): compared with `NAME.expect`, or with
  `NAME.TEST.expect` for each test named in a `// uvm-tests: T1 T2` line
  (run with `+UVM_TESTNAME=T`); `--no-jit` and `--jit`. Paths below
  `UVM_HOME` print as `$UVM_HOME`, `note:` lines are dropped. Tests are
  built with `-DUVM_NO_DPI`, those with a `// uvm-dpi` line with
  `--uvm-dpi` instead; a `// uvm-args: ...` line adds arguments.
- **FST** (`tests/fst/NAME.sv`): must write `dump.vcd` (`$dumpfile` /
  `$dumpvars`); the VCD and the FST (`--fst`, read back with `fst2vcd`) must
  hold the same value changes.
- **VPI**, **COVDB**: fixed tests in `tests/vpi/` and `tests/covdb/`; extend
  the C modules / cocotb tests (`tests/vpi/cocotb/`) and their `.expect`
  files, or the reference text in `run_cov_db.sh`.
- **CLI**: an `expect NAME CODE PATTERN CMD...` or `same NAME CMD1 -- CMD2`
  line in `tests/cli.sh`; Rust tests of the command line go in
  `tests/cli.rs` (`cargo test`, no external tools).
- **MIPS**: programs in `examples/mips/progs/*.s` (with an expected-output
  model in the `expected` function of `xtask/src/cmd/mips/golden.rs`) or
  `examples/mips/c/*.c`; see `examples/mips`.

After adding a test, run `tests/regress.sh` (or the suite alone, e.g.
`tests/regress.sh --only sv`). If it fails in `--two-state` only
because its reference output shows x or z values, add it to the matching
`tests/expected/two-state-*.txt` with the reason.

## Fuzzers

Two differential fuzzers generate a random design per seed (a seed always
gives the same design) and compare two simulations of it:

```sh
cargo xtask fuzz-jit [N_SEEDS] [FIRST_SEED]   # JIT vs interpreter (200 from 1)
cargo xtask fuzz-ref [N_SEEDS] [FIRST_SEED]   # iverilog vs talos (100 from 0)
cargo xtask fuzz-ref 1000 -j 8 --keep         # keep the failing designs
cargo xtask fuzz-ref --emit 42                # print the design of seed 42
```

- **fuzz-jit**: 4-state designs with clocked processes (several clock
  domains, asynchronous resets) and combinational ones (assign,
  always_comb, always @*) over signed and unsigned variables of 1 to 130
  bits, memories, functions, case/casez/casex and for loops, run with
  `talos run --no-jit` (the reference) and `--jit`; the outputs,
  including counts of how often processes run, must be equal. Designs the
  reference rejects or does not finish are skipped. Most seeds lower the
  JIT's compilation thresholds (`TALOS_JIT_LAZY`, `TALOS_JIT_RESPEC`; a
  failure prints them) so that general versions get compiled too. `--flags`,
  `--ref-flags` and `--ref-talos` (or `FLAGS`, `REF_FLAGS`, `REF_TALOS`)
  change the two runs, e.g. `--ref-talos old/talos --ref-flags
  '--jit --two-state' --flags '--jit --two-state'` compares two builds.
- **fuzz-ref**: Verilog designs (expressions, also in clocked and
  combinational processes the JIT compiles, nets with delays and
  strengths, parameters and generate blocks) run in
  `iverilog -g2012 -gstrict-expr-width` and in Talos; each seed gives a
  4-state design (`--no-jit`, `--jit`) and a 2-state one (`SEEDt`:
  `--jit --two-state`, `--no-jit`; `--emit-two SEED` prints it).
  `--modes int,jit,two` (or `MODES`) selects the Talos runs. The
  generator avoids constructs where iverilog deviates from IEEE
  1364/1800; the list, with examples, is at the top of
  `xtask/src/cmd/fuzz/reference.rs`. Add to it (and to the generator in
  `ref_gen.rs`) when a mismatch turns out to be an iverilog bug.

Both run the seeds in parallel (`-j N`, default: all CPUs), each in a
private directory below a private work directory (`--dir DIR`, default a
new one in `$TMPDIR`); `--keep` (or `KEEP=1`) keeps the files of failing
cases and prints their paths. A failure prints the seed and the first
differing output line; exit status 1 on a mismatch. `--talos BIN` (or
`TALOS`) selects the binary, `--timeout S` the timeout of one simulator
run.

## Tool requirements

Rust (the version in `Cargo.toml`), bash, Icarus Verilog 12 (`iverilog`,
`vvp`, and `vpi_user.h` for the C VPI test), a C compiler (`cc`), GTKWave's `fst2vcd`,
clang + ld.lld + llvm-objdump with the MIPS target (MIPS C programs);
optional: python3 with cocotb (the VPI cocotb tests), Verilator 5.020, a
uvm-core checkout (`UVM_HOME`), sv-tests and ivtest checkouts.
