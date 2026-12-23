# talos command-line reference

```
talos run [OPTIONS] FILES...         elaborate and simulate
talos FILES... [OPTIONS]             same as 'talos run'
talos check [OPTIONS] FILES...       parse and elaborate only
talos preprocess [OPTIONS] FILES...  print the preprocessed source
talos dpi-header [OPTIONS] FILES...  write the C prototypes of the DPI imports and exports
talos cov merge [-o OUT] DB...       merge functional coverage databases
talos cov report [-o OUT] DB...      report on coverage databases
talos help [COMMAND|env]             help on a command or the environment variables
talos version                        print the version (also --version, -V)
```

`talos COMMAND --help` (or `talos help COMMAND`) prints the options of one
command. Options and files may be mixed; `--` ends the options. Every valued
long option can be written `--opt VALUE` or `--opt=VALUE`, and underscores
in long options are read as hyphens (`--sv_lib` = `--sv-lib`). `talos
FILE...` without a command runs the simulation when the first argument is
an option or looks like a file (contains `.` or `/`, or exists).

All four design commands (`run`, `check`, `preprocess`, `dpi-header`) accept
the same options; a command ignores those that do not concern it, so one
command line can be reused (`talos check` with the flags of `talos run`).

Examples:

```sh
talos run -I rtl -D SIM=1 --top tb rtl/*.sv tb.sv +VERBOSE
talos tb.sv --no-jit --max-time=1000000         # talos run
talos check -f files.f                        # syntax / elaboration check
talos preprocess -I rtl top.sv -o top.pp.sv   # macros expanded
talos dpi-header tb.sv -o dpi.h               # C prototypes for DPI-C
talos run --coverage-db a.db tb.sv +SEED_A && talos run --coverage-db b.db tb.sv
talos cov merge a.db b.db -o all.db && talos cov report all.db
```

## Exit status

| code | meaning |
|------|---------|
| 0 | success |
| 1 | syntax or elaboration error, run-time error, `$fatal`, a VPI module or DPI library that cannot be loaded, an output file that cannot be written (`$error` and failed assertions are reported but change the exit status only with `--error-exit`) |
| 2 | usage error: unknown command or option, missing or invalid option value, no input files |
| 130, 143 | the simulation was stopped by SIGINT (Ctrl-C) or SIGTERM |

Usage errors name the problem and suggest the closest option or command:

```
$ talos run --foo tb.sv
talos: unknown option '--foo' (did you mean '--fst'?)
Try 'talos run --help' for more information.
```

## talos run

```
Input:
  FILES...                    Verilog / SystemVerilog source files
  -f, --file FILE             read more options and files from FILE (whitespace
                              separated; // comments and # comment lines;
                              $(VAR) and ${VAR} expand environment variables)
  -I, --include DIR           add DIR to the `include search path
  -D, --define NAME[=VAL]     define a macro (VAL defaults to 1)
  -y, --lib-dir DIR           library directory: an undefined module M is read
                              from DIR/M.v or DIR/M.sv (see --lib-ext)
  -v, --lib-file FILE         library file: only its modules that are
                              instantiated are used
  --lib-ext EXT               file extension of --lib-dir modules (repeatable;
                              default .v and .sv)
  --libmap FILE               library map file (IEEE 1800-2017 33.3): the
                              libraries of the source files, for
                              configurations (see --top)
  --relaxed-declaration-order allow a net, variable or parameter to be used
                              before its declaration (an error by default;
                              iverilog -gno-strict-declaration)
  -s, --top NAME              top-level module, or configuration that selects
                              it (repeatable; default: every module that is
                              not instantiated)
  -P, --param [TOP.]NAME=VALUE
                              override a parameter of the top-level module(s)
  --timescale UNIT/PREC       time unit / precision of modules without
                              `timescale (e.g. 1ns/1ps)
  --std VERSION               language version: 1364-1995, 1364-2001,
                              1364-2005, 1800-2005, 1800-2009, 1800-2012,
                              1800-2017, 1800-2023 (short forms such as 2005,
                              sv2017)
  --std-v VERSION             language version of .v / .vh / .vlib files
  --max-errors N              report at most N errors of the source (default
                              20, 0: all)

Simulation:
  --max-time T                stop after simulation time T (in steps of the
                              global time precision)
  --max-deltas N              stop with an error after N delta cycles without
                              time advance (a zero-delay loop; default
                              10000000, 0: no limit)
  --seed N                    random seed (same as +ntb_random_seed=N)
  +NAME[=VALUE]               plusarg for $test$plusargs / $value$plusargs
  --error-exit                exit with status 1 if the simulation reported an
                              error: $error, an assertion that failed, an
                              illegal bin hit
  --stats                     print kernel statistics and an assertion summary
                              to stderr

Engine:
  --jit                       compile processes to native code (the default;
                              same 4-state results as the interpreter)
  --no-jit                    interpret every process (the reference engine)
  --two-state                 2-state simulation (needs the JIT); faster (x/z
                              initial values and x/z written by compiled code
                              become 0, like Verilator)
  --jit-report                list what was compiled and why not

Waveforms:
  --wave FILE                 write the waveform of the whole run to FILE,
                              without $dumpvars in the design: FST for a .fst
                              file name or with --fst, else VCD. The design's
                              $dumpfile, $dumpvars, $dumpoff ... are ignored
  --wave-scope NAME           with --wave: only this scope (and those below it)
                              or variable, by its hierarchical name, as top.dut
                              (repeatable)
  --wave-depth N              with --wave: only N levels of scopes, 1: without
                              those below (default 0: all levels)
  --fst                       write $dumpfile / $dumpvars waveforms as FST
                              instead of VCD (a .fst file name also selects
                              FST); without --wave, waveforms are written only
                              when the design calls $dumpvars

Timing:
  --specify                   apply specify blocks: module path delays, timing
                              checks and $sdf_annotate (the default)
  --no-specify                ignore specify blocks and $sdf_annotate
                              (iverilog's default): zero-delay paths, no timing
                              checks, delayed signals are copies
  --delay-select min|typ|max  the value of min:typ:max expressions that is used
                              (default typ; -Tmin / -Ttyp / -Tmax as in
                              iverilog)

Coverage:
  --coverage                  print a functional coverage report at the end
  --code-coverage             collect statement, toggle and FSM state coverage
                              (also enabled when the design asks $coverage_get
                              for them); --coverage and --coverage-report then
                              include a code coverage report
  --coverage-db FILE          save the functional coverage database to FILE at
                              the end (as $set_coverage_db_name does); see
                              'talos cov'
  --coverage-report FILE      write the functional coverage report to FILE

VPI:
  --vpi PATH[:ENTRY]          load the VPI module at PATH; call ENTRY instead
                              of vlog_startup_routines if given
  --vpi-dir DIR               directory searched by --vpi-module
  --vpi-module NAME           load VPI module NAME (NAME, NAME.vpi, NAME.so or
                              NAME.vpl in the --vpi-dir directories or the
                              current directory)

DPI:
  --sv-lib PATH|NAME          load a DPI-C shared library: PATH, or NAME,
                              NAME.so or libNAME.so in the --sv-root
                              directories or the current directory
  --sv-root DIR               directory searched for --sv-lib libraries
  --sv-liblist FILE           load the DPI-C libraries listed in FILE (one per
                              line, # comments)
  --uvm-dpi                   compile UVM's own DPI-C code (src/dpi/uvm_dpi.cc
                              of the UVM sources being compiled, or of
                              $UVM_HOME) with the C++ compiler into a cached
                              library and load it (see 'talos help env')
  --dpi-header FILE           also write the C prototypes of the DPI imports
                              and exports to FILE (see 'talos dpi-header')

General:
  -h, --help                  print this help
  --                          end of options: every later argument is a file

Compatibility aliases (iverilog / vvp / Questa / Xcelium spellings):
  -c FILE, -F FILE            --file FILE
  -DNAME[=VAL], -IDIR, -yDIR, -YEXT, -vFILE, -PNAME=VALUE
                              value attached to the short option
  +define+NAME[=VAL]+...      --define (each name)
  +incdir+DIR+...             --include (each directory)
  +timescale+UNIT/PREC        --timescale UNIT/PREC
  -g1995, -g2001, -g2001-noconfig, -g2005
                              --std 1364-1995 / 1364-2001 / 1364-2005
                              (iverilog)
  -g2005-sv, -g2009, -g2012   --std 1800-2005 / 1800-2009 / 1800-2012
                              (iverilog)
  +libext+EXT+..., -Y EXT     --lib-ext (each extension)
  -l FILE                     --lib-file FILE
  -sNAME                      --top NAME
  -gspecify, -gno-specify     --specify / --no-specify
  -gno-strict-declaration     --relaxed-declaration-order (iverilog; also
                              -gno-strict-net-var-declaration and
                              -gno-strict-parameter-declaration)
  -E                          talos preprocess (iverilog)
  -o FILE                     ignored (iverilog output file); with -E: --output
  other -g*, -W*, -V, -i, -u, -Mall=*
                              ignored (iverilog)
  -Tmin, -Ttyp, -Tmax         --delay-select min / typ / max (iverilog)
  -p X, -N X                  ignored with their value (iverilog)
  -M DIR, -MDIR               --vpi-dir DIR (vvp)
  -m NAME, -mNAME             --vpi-module NAME (vvp)
  +ntb_random_seed=N          --seed N
  -fst                        --fst
  -sv_lib NAME, --sv_lib NAME --sv-lib NAME (Questa / Xcelium)
  -sv_root DIR                --sv-root DIR
  -sv_liblist FILE            --sv-liblist FILE
  -dpiheader FILE             --dpi-header FILE
  --any_option                --any-option (underscores in long options become
                              hyphens)

```

### Errors and the exit status

The simulation goes on after `$error`, so by default only `$fatal` and
run-time errors make the exit status 1. With `--error-exit` any message
printed as `ERROR:` does, at the end of the run. An assertion with an `else`
action of its own counts only if the action calls `$error` (or `$fatal`);
UVM's `uvm_error` messages, printed with `$display`, do not count.

### Stopping a simulation, endless loops

Ctrl-C (SIGINT) or SIGTERM ends a running simulation as `$finish` would:
the current process is left (also in the middle of a loop), the `final`
blocks run, and waveforms, coverage databases and reports are completed.
Talos prints the simulation time and, if a loop was interrupted, its process
and source line, and exits with status 130 (SIGINT) or 143 (SIGTERM). A
second signal (more than 0.3 s later) ends the process at once. A signal is noticed between
processes and at loop iterations, not inside a DPI or VPI routine or the
constraint solver.

Three kinds of loops without time advance are run-time errors (exit status 1):

- a loop within a process whose condition holds and that nothing in it can
  change or leave, such as `while (!done);` or `forever` without a delay
  (reported after its first iteration);
- processes that keep waking each other in one time step, after
  `--max-deltas` delta cycles; the message names the processes. A delta cycle
  is here one round of running the processes that are ready;
- a loop containing timing controls that are never reached, after 50 million
  steps of the process.

Other endless loops (`while (x != 3) x = x + 2;`) are not detected: stop them
with Ctrl-C to see where they are.

## talos check

Parses and elaborates without simulating; prints `ok: N variables, ...` to
stderr and exits 0, or reports the error and exits 1. Options that matter:
the Input options, `--no-specify`, `--dpi-header FILE`.

Options of `check` only:

```
  --lint                      warn about legal code that is likely wrong (see
                              docs/lint.md); `// talos lint_off RULE` on a line
                              turns a rule off for it
  --no-lint RULE,...          --lint without these rules
  --lint-error                --lint, with exit status 1 if there is a warning
```

A run with errors reports all it finds, up to `--max-errors`: the syntax
errors, or without those the errors of the semantic checks, or of the
elaboration. An error that likely follows from another one is left out.

## talos preprocess

Prints the preprocessed source: macros expanded, `` `include `` files
inserted, conditional sections resolved, one output line per source line,
with `` `line `` directives where the file or line changes and the
`` `timescale `` directives kept. The output can be fed back to talos (or
another tool). Options: `-f`, `-I`, `-D`, `--timescale`, `--std`,
`--std-v`, `-o/--output FILE`. `talos run -E` (iverilog) is the same
command.

## talos dpi-header

Elaborates the design and writes a C header with the prototypes of its
DPI-C imports (implemented in C) and exports (callable from C) to stdout or
to `-o FILE`. The header includes `svdpi.h` (`contrib/dpi`) and is guarded
by `TALOS_DPI_PROTOTYPES_H`. `talos run|check --dpi-header FILE` (also
`-dpiheader FILE`) writes the same header as a side effect.

## talos cov

```
Usage: talos cov merge [-o OUT] DB...
       talos cov report [-o OUT] DB...

Functional coverage databases, as saved by 'talos run --coverage-db FILE'
or $set_coverage_db_name:
  merge    merge the databases into one (to stdout, or to OUT)
  report   print the coverage report of the merged databases

Options:
  -o, --output OUT            write to OUT instead of stdout
  -h, --help                  print this help

Exit status: 0 success, 1 a database cannot be read or OUT written,
2 usage error.
```

## Environment variables (`talos help env`)

```
General:
  CC                  C compiler used to build the stubs of DPI-C exports
                      where they are not generated directly (default cc)
  TALOS_DPI_EXPORT_CC=1  compile the stubs of DPI-C exports with the C compiler
                      instead of writing them directly (x86-64 Linux)
  CXX                 C++ compiler used by --uvm-dpi (default c++)
  UVM_HOME            UVM installation used by --uvm-dpi when the UVM
                      sources are not among the files and include directories
  TALOS_CACHE_DIR     where --uvm-dpi keeps the libraries it builds (default
                      $XDG_CACHE_HOME/talos or ~/.cache/talos)
  $(VAR), ${VAR}      expanded in command files (-f FILE)

Debugging aids:
  TALOS_PP            print the preprocessed token stream (file:line: tokens)
                      to stderr before parsing ('talos preprocess' prints
                      re-readable source)
  TALOS_TRACE_CALLS   print every function and task call of the interpreter
  TALOS_RAND_DEBUG    print constraint solver statistics for randomize()

JIT debugging and tuning (not with --no-jit; for developers, may change):
  TALOS_JIT_TIME      print JIT compilation times to stderr
  TALOS_JIT_DUMP=NAME print the Cranelift IR and disassembly of the compiled
                      function NAME to stderr
  TALOS_JIT_PERFMAP   write /tmp/perf-PID.map for perf; with the value 'bin'
                      also write each function's code to
                      /tmp/jit-PID-NAME.bin
  TALOS_JIT_CHUNK=N   split large compilation units into chunks of at most
                      N processes (default 32)
  TALOS_JIT_LAZY=N    calls interpreted before a lazily compiled function is
                      compiled (default 16)
  TALOS_JIT_RESPEC=N  entries of a unit's general 4-state version before it
                      is specialized (default 256)
  TALOS_JIT_NOOPS     do not compile statements of thread code (initial
                      blocks, tasks): only static processes are compiled
```
