# Talos

Talos is a SystemVerilog simulator written in Rust. It has an event-driven
4-state simulation kernel (an interpreter) and an optional Cranelift-based JIT
that compiles processes to native x86-64 code. It is a single self-contained
binary: no separate compile step, no generated C++, no external toolchain
needed for ordinary simulations.

Version 0.1.0. Supported platform: **Linux x86_64 only**.

## Build and install

Requirements: a recent stable Rust toolchain (see `rust-version` in
`Cargo.toml`) and a C compiler (`cc`) for the build (the VPI/DPI glue is small
C code compiled by `build.rs`).

```
cargo build --release          # produces target/release/talos
cargo install --path .         # installs talos into ~/.cargo/bin
```

`cargo build --profile dist` builds a smaller binary (stripped, thin LTO).

## Quick start

```
talos run design.sv                  # 4-state, processes compiled to native code (JIT)
talos run --no-jit -s top a.sv b.sv  # interpreter only, choose the top module
talos run --two-state d.sv           # 2-state JIT (fastest; x/z become 0, like Verilator)
talos check design.sv                # parse and elaborate only
talos check --lint design.sv         # and warn about suspicious code (docs/lint.md)
talos cov report all.db              # report of a coverage database
talos preprocess -o out.sv design.sv # preprocessed source
talos run --std-v 1364-2005 a.v b.sv # Verilog keyword set for .v files
talos design.sv                      # same as 'talos run design.sv'
```

See `talos help` (or `talos help COMMAND`, `talos help env`) for all options,
and [docs/cli.md](docs/cli.md) for the full reference. Exit codes: 0 ok,
1 error (including `$fatal`), 2 usage error.

### Language versions

The default keyword set is IEEE 1800-2017 (1800-2023 has the same keywords;
its new language features are always available).
`--std VERSION` selects another one for all files and `--std-v VERSION` one
for `.v`/`.vh`/`.vlib` files; versions are 1364-1995, 1364-2001,
1364-2001-noconfig, 1364-2005, 1800-2005, 1800-2009, 1800-2012, 1800-2017,
1800-2023
(short forms 1995, 2001, 2005, sv2005 ... sv2017; iverilog's `-g2005` etc.).
`` `begin_keywords "VERSION" `` / `` `end_keywords `` select a keyword set
for a region of source, across included files. Under an older set, newer
keywords such as `logic` or `bit` are ordinary identifiers.

### Libraries and configurations

A library map file (IEEE 1800-2017 33.3) assigns the source files to
libraries; modules of the same name can then be in different ones. A
`config` selects which of them an instance gets, and is used when `--top`
names it:

```
$ cat lib.map
library rtlLib rtl/*.v;
library gateLib gates/;
$ cat cfg.v
config gates_in_dut;
  design work.tb;
  default liblist rtlLib work;
  instance tb.dut liblist gateLib;
endconfig
$ talos run --libmap lib.map --top gates_in_dut cfg.v tb.v rtl/*.v gates/*.v
```

Files that no declaration of the map matches are in library `work`. `%l`
prints the library and cell of an instance.

### Waveforms

`$dumpfile`/`$dumpvars` write a VCD file (default name `dump.vcd`). With
`--fst` the waveform is written in the FST format instead (also chosen by a
`.fst` file name).

`--wave FILE` writes the waveform of the whole run without any `$dumpvars` in
the design; `--wave-scope` and `--wave-depth` select a part of the hierarchy:

```
talos run --wave out.fst tb.sv
talos run --wave out.fst --wave-scope top.dut --wave-depth 2 tb.sv
```

### Functional coverage

```
talos run --coverage design.sv                  # report at the end of the run
talos run --coverage-db run1.db design.sv       # save the coverage database
talos run --coverage-report cov.txt design.sv   # write the report to a file
talos cov merge -o all.db run1.db run2.db       # merge databases
talos cov report all.db                         # report of a (merged) database
```

`$set_coverage_db_name`, `$load_coverage_db`, `$coverage_save` and
`$coverage_merge` are supported inside the design.

`talos run --code-coverage --coverage design.sv` adds statement, toggle and
FSM state coverage to the report; `$coverage_control`, `$coverage_get_max`
and `$coverage_get` with `SV_COV_STATEMENT`, `SV_COV_TOGGLE` or
`SV_COV_FSM_STATE` (and scope arguments) work in the design, and enable
code coverage by themselves.

### Specify blocks and SDF

Specify blocks are applied by default: module path delays (edge-sensitive,
conditional and `ifnone` paths, paths to selected bits, 1/2/3/6/12 delay
values, `PATHPULSE$` pulse limits), timing checks (`$setup`, `$hold`,
`$setuphold`, `$recovery`, `$removal`, `$recrem`, `$width`, `$period`,
`$nochange`, `$skew`, `$timeskew`, `$fullskew`) with notifiers, conditions
and negative limits (delayed signals), and `$sdf_annotate` (IEEE 1497 SDF:
`IOPATH` with edges, `COND` / `CONDELSE`, `INTERCONNECT`, `PORT`,
`DEVICE`, `PATHPULSE`, `ABSOLUTE` / `INCREMENT`, `TIMESCALE`, min:typ:max
selection with `-Tmin|typ|max` or the MTM argument, hierarchical and
wildcard `INSTANCE` paths, timing check entries). Designs without specify
blocks are not affected. `--no-specify` (or `-gno-specify`, iverilog's
default) ignores them. See [examples/sdf](examples/sdf) for a gate-level
netlist with an SDF file.

### VPI and cocotb

```
talos run -M DIR -m mymodule design.sv     # load DIR/mymodule.vpi (or .so), like vvp
talos run --vpi path/lib.so[:entry] d.sv   # load a VPI module by path
```

The binary exports the `vpi_*` API, so ordinary VPI modules work, and so does
cocotb through its Icarus VPI library. See [contrib/cocotb](contrib/cocotb/README.md)
for the makefile and Python runner integration (`SIM=talos`). VPI modules run
with the JIT like any other design: a VPI force hands the compiled code that
writes the forced signal back to the interpreter.

### DPI-C

```
talos run -sv_lib mylib -sv_root DIR design.sv   # load DIR/libmylib.so (also mylib, mylib.so)
talos run --sv-lib path/to/lib.so design.sv      # load a shared library by path
talos run -sv_liblist libs.txt design.sv         # libraries listed in a file
talos run --dpi-header dpi.h design.sv           # write C prototypes of the imports/exports
```

DPI imports work with a plain shared library (`cc -shared -fPIC`). The C
stubs of design **exports** are generated at run time as a small shared object
on x86-64 Linux, so no C compiler is needed; on other platforms (or with
`TALOS_DPI_EXPORT_CC=1`) they are compiled with the system C compiler, `cc` or
`$CC`.
The C-side API headers are [contrib/dpi/svdpi.h](contrib/dpi/svdpi.h),
[vpi_user.h](contrib/dpi/vpi_user.h) and
[sv_vpi_user.h](contrib/dpi/sv_vpi_user.h) (include them with
`-Icontrib/dpi`); DPI-C code may call the VPI routines too.

### UVM

Talos can elaborate and run the Accellera UVM library (tested with
uvm-core 2020.3.1), with or without UVM's own DPI-C code. `--uvm-dpi`
compiles that code (`src/dpi/uvm_dpi.cc`: register-model backdoors and the
`uvm_hdl_*` routines, regular expressions in `uvm_config_db` lookups, the
command-line reader) with the system C++ compiler (`c++` or `$CXX`) once,
keeps the library in a cache and loads it:

```
talos run --uvm-dpi +incdir+$UVM_HOME/src \
    $UVM_HOME/src/uvm_pkg.sv tb.sv +UVM_TESTNAME=my_test
```

The same library can be built by hand and loaded with `--sv-lib`
(UVM's generic VPI variant of its backdoor code is selected with `-DVCS`;
the headers are in `contrib/dpi`):

```
c++ -shared -fPIC -DVCS -Icontrib/dpi $UVM_HOME/src/dpi/uvm_dpi.cc -o uvm_dpi.so
talos run --sv-lib ./uvm_dpi.so +incdir+$UVM_HOME/src $UVM_HOME/src/uvm_pkg.sv tb.sv
```

Without a C++ compiler, build UVM without its DPI code (`-DUVM_NO_DPI`):
backdoors are then unavailable and configuration lookups take globs only.

## Features

- IEEE 1800 SystemVerilog design and verification subset: modules,
  interfaces, packages, programs, generate, parameters, structs, unions
  (tagged unions and pattern matching included), enums, typedefs, dynamic/associative arrays, queues, strings, classes
  (inheritance, virtual methods, parameterized classes, nested classes),
  mailbox/semaphore/process, `fork`/`join` variants, events, clocking and
  virtual interfaces, constrained randomization (`rand`/`randc`, `randomize
  with`, `inside`, `dist`, `solve before`), functional coverage, concurrent
  assertions (SVA sequences and properties), `$display`-family formatting,
  file I/O and `$fscanf`/`$sscanf`.
- Verilog gate/switch-level modeling: gate primitives, UDPs, drive strengths,
  net resolution (`wire`, `tri`, `wand`, `wor`, ...), `tran` and MOS
  switches, `force`/`release`, `defparam`, `specify` blocks and SDF.
- A C preprocessor compatible with the usual SystemVerilog `` ` `` directives
  (macros with arguments and defaults, token pasting, `` `ifdef ``,
  `` `include ``, `` `timescale ``).
- Garbage-collected class objects, per-process random number generators
  (IEEE 1800-2017 18.14), `$random`/`$urandom` results compatible with
  iverilog.
- Cranelift JIT, on by default (`--no-jit` interprets), with 4-state code
  and a `--two-state` fast mode.
- VPI (including cocotb), DPI-C, VCD and FST waveforms, functional coverage
  databases.

An example design (a MIPS CPU with UART, tested against a golden model and
against iverilog/Verilator) is in [examples/mips](examples/mips).

## Compared with other simulators

- **iverilog** (Icarus Verilog): Talos follows iverilog behavior closely for
  Verilog-2005 constructs (command line, `$random` sequences, scheduling
  details) and the test suite compares against it directly. Talos adds much
  more SystemVerilog (classes, randomization, coverage, SVA, UVM, DPI) and a
  JIT. iverilog supports more platforms and has a mature VVP ecosystem.
- **Verilator**: Verilator translates a (mostly 2-state, synthesizable-style)
  design to C++ and is generally faster on large synthesizable designs.
  Talos is an event-driven 4-state simulator: it handles x/z, delays,
  gate/switch models, classes and testbench code without a C++ compile step.
  `--two-state` gives Verilator-like 2-state semantics.
- Both comparisons are about design intent, not benchmarks; see
  [docs/limitations.md](docs/limitations.md) for what Talos does not (fully)
  support.

## Tests

`tests/regress.sh` (= `cargo xtask regress`) runs the suites below in tiers
and checks the results against the expected-failure lists in
`tests/expected/`; it exits non-zero on any unexpected failure or build
warning. See [tests/README.md](tests/README.md) for the suites, tiers and
how to add tests.

```
tests/regress.sh                # quick: build, cargo test, CLI, E1/E2/DPI/SV
tests/regress.sh full -j 4      # + 2-state, VPI, FST, coverage DB, UVM, MIPS, fuzzers
tests/regress.sh ext            # sv-tests and ivtest (SV_TESTS, IVTEST)
```

All test scripts are in `tests/` and are run from anywhere; they use
`target/release/talos` (override with `TALOS=...`) and write their artifacts
to `$OUT` (a directory below `/tmp` by default).

```
cargo test --release            # integration tests (tests/cli.rs), no external tools
bash tests/run_e1.sh            # Verilog tests vs iverilog (or .expect files)
bash tests/run_e2.sh            # more iverilog-compat tests
bash tests/run_sv.sh            # SystemVerilog feature tests, --no-jit and JIT
bash tests/run_dpi.sh           # DPI-C tests (needs cc)
bash tests/run_vpi.sh           # VPI C module and cocotb tests
bash tests/run_fst.sh           # FST vs VCD comparison (needs fst2vcd)
bash tests/run_cov_db.sh        # coverage database flow
UVM_HOME=/path/to/uvm-core bash tests/run_uvm.sh
cargo xtask fuzz-jit 1000       # differential fuzzing: JIT vs interpreter
cargo xtask fuzz-ref 1000       # differential fuzzing: talos vs iverilog
```

The suites run the default engine (the JIT); `FLAGS="--no-jit"` or
`FLAGS="--two-state"` runs the E1/E2/DPI suites in those modes (tests that
rely on x/z values are expected to differ under `--two-state`; they are
listed in `tests/expected/two-state-*.txt`). Required tools: iverilog 12 (E1, E2, SV
suites), a C compiler; optional: Verilator 5.020 (`VERILATOR=1` in
`run_dpi.sh`, `examples/mips`), cocotb (VPI test), and a checkout of
[uvm-core](https://github.com/accellera-official/uvm-core) for `UVM_HOME`.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option.
