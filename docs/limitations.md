# Known limitations (0.1.0)

Talos 0.1.0 targets Linux x86_64 only. This page lists known gaps and
behaviors that differ from the language standard or from other simulators.
Constructs Talos cannot handle are normally rejected at elaboration with an
error message naming the construct (or, for concurrent assertions, skipped
with a `note:`).

## Simulation modes

- **`--two-state` treats initial x/z as 0.** Variables start at 0 instead of
  `x`, and x/z written by compiled code become 0, as in Verilator. Tests that
  depend on x/z propagation behave differently (the E1/E2 suites record these
  as expected differences). `--two-state` cannot be combined with `--no-jit`.
- **Processes calling DPI run interpreted under the JIT.** A process that
  calls a DPI import (or is reached from an exported task) is not compiled;
  it runs in the interpreter inside an otherwise compiled design.

## Language

- **Strings have a fixed capacity of 2048 characters.** Longer values are
  truncated.
- **Virtual interfaces and clocking blocks.** Clocking blocks accessed through
  a virtual interface handle are not fully supported.
- **Sub-array arguments and `ref` arrays are copied.** Passing a slice of an
  unpacked array, or an unpacked array by `ref`, copies it in and out
  instead of aliasing it, so writes through an alias are not seen until the
  call returns. Unpacked arrays of containers (dynamic arrays, queues,
  associative arrays) as arguments, and some comparisons and array methods
  on multi-dimensional arrays of containers, are rejected.
- **Containers of fixed-size arrays hold packed elements.** Queues, dynamic
  and associative arrays whose element is a fixed-size unpacked array of
  integral values (`int q[$][2]`, `pair_t d[]`) are supported, but arrays of
  `real`, `string` or `event` as the element type are rejected, and `%p`
  prints enumeration elements as numbers.
- **Dynamic arrays, queues and associative arrays inside structs** are not
  supported; nonblocking assignment of a whole container is not supported.
- **Built-in classes cannot be extended**, and containers cannot be put into
  mailboxes.
- **`wand`/`wor` (`triand`/`trior`) strength rules** are simplified compared
  with IEEE 1364/1800 net resolution.
- **Concurrent assertions**: unsupported SVA features are skipped with a note
  rather than checked.
- **Local variables in sequences and properties** (16.10): local variables
  of unpacked array, class, container or event type, sampled value functions
  (`$past`, `$rose`, ...) of local variables, and a local variable passed to
  a sequence whose `.triggered` / `.matched` is used are not supported.
  Match items cannot be attached to a sequence that can match empty.
  Subroutine calls attached to a sequence run at every match of every
  attempt, but two threads of one attempt that reach the same match with
  the same local variable values run them once.
- **Assertion control tasks** (`$assertcontrol`, `$asserton`, ...): a
  `levels` argument without a list of scopes is ignored (the task applies to
  every assertion), and the `unique`/`unique0`/`priority` assertion types
  (bits 32, 64, 128) select nothing because violations of `unique` and
  `priority` are not checked. Kill also drops the pending reports of
  deferred immediate assertions.
- **`seq.triggered` outside assertions** is evaluated when read (`if`,
  `wait`, `@`); a continuous assignment or `always_comb` reading it is
  re-evaluated at a new match but not when the triggered state ends at the
  end of the time step.
- **Constraint solving**: real-valued constraints and `foreach` constraints
  with more than one loop variable are not supported. The solver is not
  guaranteed to produce the same sequences as other simulators; randomization
  is deterministic for a given `--seed`.
- **Not implemented**: `process::suspend`/`resume`; clocking blocks and procedural `##n` cycle delays;
  `type(expr)'(x)` casts; the `%+d` format flag; streaming into
  multi-dimensional unpacked arrays and `{>>{f}} = g` with a whole fixed array
  on the right-hand side.
- **`unique` / `priority`** are parsed but violations are not reported
  (also for `case ... matches`).
- **Tagged unions** (7.3.2, 11.9) use the packed layout also when unpacked
  (tag in the most significant bits, the member right-justified, zero
  padding written by `tagged` expressions). Reading or writing a member that
  is not the current one is a run-time error that ends the simulation (the
  LRM gives no value for it). `%p` prints a tagged union as `tagged member
  value`. Processes with tagged union member accesses or pattern-matching
  conditional expressions run in the interpreter (the JIT does not compile
  them).
- **Language versions**: under a 1364 keyword set (`--std`, `` `begin_keywords ``)
  SystemVerilog-only syntax is still accepted rather than reported, and
  `chandle` is always treated as a type name.
- **Timing**: specify blocks, timing checks and `$sdf_annotate` are only
  active with `--specify`.
- **`` `__LINE__ `` in a multi-line macro call**: the standard does not say
  which line it is; Talos reports the line of the closing parenthesis, as
  iverilog and Verilator do.

## UVM

UVM (Accellera uvm-core 2020.3.1) elaborates and runs the test benches in
`tests/uvm`, which cover the core features (components, phasing, factory,
objections, TLM, sequences, a register model). Advanced features beyond
these are untested. The DPI parts of UVM must be disabled (`-DUVM_NO_DPI`),
which removes the regular-expression and backdoor helpers.

## DPI-C

- The disable notification of an import task (IEEE 1800 section 35.9) is
  delivered only when the task is disabled by `disable fork` or by
  `process::kill`; other forms of `disable` do not reach the C side.
- Exported *tasks* with array arguments are not supported (exported
  functions are).
- Design exports are compiled with the system C compiler at run time, so `cc`
  (or `$CC`) must be installed when a design uses `export "DPI-C"`.

## VPI

- Class objects are not exposed as VPI objects.
- `vpi_put_value` ignores strength (`vpiStrengthVal` writes).
- `cbStmt` and similar statement-level callbacks are accepted but never
  called; `cbValueChange` reports the value at the end of each process step,
  so a glitch inside a single process step is not reported.
- Forcing individual elements of unpacked arrays through VPI is not
  supported.
- `vpiShortIntVal`, `vpiLongIntVal` and `vpiRawTwoStateVal` formats are not
  implemented. `compiletf` runs at the first call of a system task.
- `vpiReset` is refused by `vpi_control`.

## Platform

Only Linux x86_64 is supported and tested. The JIT generates x86-64 code
through Cranelift; other platforms and CI are not part of 0.1.0.
