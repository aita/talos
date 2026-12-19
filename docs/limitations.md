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
- **DPI calls from compiled code go through the interpreter.** Processes
  that call DPI imports are compiled; the call itself runs in the kernel.
  A function with only scalar inputs has its formals stored by compiled
  code (a clocked process calling a small C function 500 000 times runs in
  about 35-50% of the interpreted time). The interpreter evaluates the whole
  call of an import *task* (without exported tasks in the design), of a
  void function, and of a function with output / inout, array, real or
  string arguments (about 70-85% of the interpreted time: the marshaling
  dominates). Imported tasks that run as coroutines (the design exports a
  task, which may consume time) and the bodies of exported functions and
  tasks always run in the interpreter.

## Language

- **Clocking blocks** (14): `let` declarations inside a clocking block are
  rejected. An edge-qualified skew (`input negedge #2 x`, `output posedge
  y`) whose edge differs from the clocking event's samples (drives) at that
  edge of the clocking event's signal; without a delay the skew is `#0`
  (the LRM does not say), and it needs a clocking event of one signal. A
  synchronous drive (`cb.out <= v`) issued in
  a time step where the clocking event has already occurred is applied in
  that cycle after the output skew, as 14.16 describes; Verilator applies it
  one cycle later.
- **User-defined nettypes** (6.6.7): the resolution function receives one
  value per continuous driver, in elaboration order; a driver of part of the
  net contributes the whole net value with its other bits at their initial
  value. `interconnect` nets (6.6.8) are elaborated as wires of their
  declared width.
- **Coverage control** (20.14): `$coverage_control` ignores its scope
  arguments and applies to covergroups; there is no toggle, statement or
  FSM state coverage (`SV_COV_NOCOV`).
- **Sub-array arguments are copied.** A whole unpacked array passed by
  `ref` is an alias of the actual, but a sub-array or slice of an unpacked
  array (or an element of a container of fixed-size arrays) passed to an
  `output`, `inout` or `ref` argument is copied in and out, so writes
  through the formal are not seen by other processes until the call
  returns. Unpacked arrays of containers (dynamic arrays, queues,
  associative arrays) as arguments, and some comparisons and array methods
  on multi-dimensional arrays of containers, are rejected.
- **Containers of fixed-size arrays hold packed elements.** Queues, dynamic
  and associative arrays whose element is a fixed-size unpacked array of
  integral or `real` values (`int q[$][2]`, `real rq[$][2]`, `pair_t d[]`)
  are supported, but arrays of `string` or `event` as the element type are
  rejected, and `%p` prints enumeration elements as numbers.
- **Dynamic arrays, queues and associative arrays inside structs** are not
  supported; nonblocking assignment of a whole container is not supported.
- **Built-in classes cannot be extended**, and containers cannot be put into
  mailboxes.
- **`force`/`release` of an element of an unpacked array of nets**, and of a
  bit or part select with a variable index, are not supported (an element
  index that is out of range or unknown in a constant select is a no-op).
- **Concurrent assertions**: these SVA features are skipped with a note
  (`concurrent assertion ignored: ...`) rather than checked: multiply-clocked
  sequences and properties (16.13: a clocking event inside a sequence or
  property that differs from the leading one), timing controls in the
  action blocks of concurrent assertions, and the local variable arguments
  of `.triggered` / `.matched` described below.
- **Local variables in sequences and properties** (16.10): a local variable
  passed to a sequence whose `.triggered` / `.matched` is used makes a match
  of the sequence count for a thread when the sequence holds with the value
  the thread's variable has at the point of use; the argument may only be
  read in boolean expressions that a thread of the sequence reaches once
  (not under a repetition, `first_match` or the left side of `throughout`),
  not in sampled value functions, match items, clocking events or `if`
  conditions. The previous value of a sampled value function (`$past`,
  `$rose`, `$fell`, `$stable`, `$changed`) of an expression reading local
  variables is the one it had at the end of the previous tick of its clock
  (the assertion's, or the clocking event given to it) in the same thread,
  with the thread's local variables as they were then; before the thread's
  first tick it is the expression's value at time 0 with the local
  variables at their initial values (the LRM does not define it). Whole
  unpacked arrays, containers and class handles are compared by value
  (`===`); `$rose` / `$fell` of them are rejected. Subroutine calls attached
  to a sequence run at every match of every attempt, but two threads of one
  attempt that reach the same match with the same local variable values run
  them once. Match items attached to a sequence that can match empty apply
  to its non-empty matches only (`(R, items)` is `R ##0 (1, items)`, Annex
  F).
- **Assertion control tasks** (`$assertcontrol`, `$asserton`, ...): with a
  `levels` argument and no list of scopes, the task applies to the
  assertions of the module instance of the call and the given number of
  instance levels below it (0: all); without `levels` it applies to every
  assertion. Kill also drops the pending reports of deferred immediate
  assertions.
- **`seq.triggered` outside assertions**: a continuous assignment or
  `always_comb` reading it is re-evaluated at a new match and when the
  triggered state ends, at the start of the next time step.
- **Constraint solving**: real-valued constraints and `foreach` constraints
  with more than one loop variable are not supported. The solver is not
  guaranteed to produce the same sequences as other simulators; randomization
  is deterministic for a given `--seed`.
- **Streaming into several targets**: a `with [range]` item on a dynamic
  array or queue must start at index 0, and a multi-dimensional unpacked
  array can only be the sole target of a streaming assignment.
- **`unique` / `priority` violations** (12.4.2, 12.5.3) are reported as
  warnings (`'unique if' statement violated ...`) when the process
  resumes or at the end of the time step, like deferred assertions, and the
  simulation continues.
- **`let` declarations** (11.12): names in the body of a `let` declared in
  a module or block that are not formal arguments are looked up where the
  `let` is used, not where it is declared (package `let`s resolve them in
  the package).
- **Ports and connections**: the members of a concatenation port
  (`.b({hi, lo})`) are connected through copies, without net collapsing or
  port coercion; `` `unconnected_drive `` is ignored (unconnected inputs
  float to `z`).
- **`$unit` declarations** that follow a module in the source are visible
  in it.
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

- Design exports are written as a small ELF shared object (no C compiler
  needed) on x86-64 Linux. On other platforms, and with
  `TALOS_DPI_EXPORT_CC=1`, they are compiled with the system C compiler at
  run time, so `cc` (or `$CC`) must be installed there.

## VPI

- Class objects are exposed as `vpiClassVar` (variables of class type),
  `vpiClassObj` (`vpi_handle(vpiClassObj, var)`), their properties
  (`vpi_iterate(vpiVariables, obj)`, with their declared types; array
  properties as `vpiArrayVar` with `vpiArrayType` and their elements),
  `vpiClassDefn`, methods (`vpiMethods`: the methods the design elaborated;
  a non-virtual method that is never called has no code and is not listed)
  and constraint blocks (`vpiConstraint`: name, `vpiIsConstraintEnabled`;
  their expressions are not exposed). A handle of an object stays valid
  only while the object lives.
- `vpi_put_value` with `vpiStrengthVal` writes the logic value and, for a
  net with strength, its strength; a variable is always strong. A write is
  overwritten by the net's drivers at their next change, as for any write.
- Processes (`vpiProcess` of a module: `vpiInitial`, `vpiAlways` with
  `vpiAlwaysType`, `vpiFinal`) and their statements (`vpiStmt`, the
  statements of a block, `vpiCondition` / `vpiElseStmt` ...) are exposed
  with their type, file and line; `cbStmt` on a statement handle fires
  before each execution of the statement. Once a `cbStmt` callback has been
  registered, the whole design runs in the interpreter for the rest of the
  run (compiled code has no statement boundaries); without one the JIT is
  unchanged. The event control of an `always @(...)` is not a statement
  object; the body of a task has line 0. `cbError` reports the errors of
  VPI routines (those `vpi_chk_error` returns), not simulation errors.
  `cbUnresolvedSystf` is refused: an unknown system task or function is an
  error at elaboration, before a VPI module could define it.
- `cbValueChange` reports every change of the object, also one that does
  not last (a variable written twice in one process step), each with the
  value it changed to. The callbacks run when the writing process
  suspends, not inside the assignment, so `vpi_get_value` in the callback
  reads the latest value; the callback's own `value` field is the one at
  the change. While such a callback is registered, compiled code that may
  write the watched variable more than once in one run is interpreted.
- `vpiShortIntVal`, `vpiLongIntVal`, `vpiShortRealVal`, `vpiRawTwoStateVal`
  and `vpiRawFourStateVal` are accepted by `vpi_get_value` / `vpi_put_value`
  as an extension: IEEE 1800 defines them only for `vpi_get_value_array` /
  `vpi_put_value_array`, whose `s_vpi_value` union has no member for them.
  A short integer is in `integer`, a long integer or a short real in the
  first bytes of the union, a raw value behind `misc` as `ceil(w/8)` bytes
  (least significant first; the four-state format has the a plane followed
  by the b plane, with x = a 1, b 1 and z = a 0, b 1). The standard does not
  fix the raw layout; this one is used also in the value arrays.
  `vpi_get_value_array` / `vpi_put_value_array` read and write consecutive
  elements of an array of variables. `compiletf` runs at the first call of a
  system task.
- `vpi_control(vpiReset)` returns 0 and reports a warning: resetting would
  have to restore the whole simulation (compiled code, DPI libraries and VPI
  modules with their own state, the heap and the initial blocks), which the
  standard leaves to the simulator (`$reset` is not part of IEEE 1800).
- Forced elements of unpacked arrays keep the forced bits against writes
  until released; like other variables they keep their value after a
  release until the next write (nets of an array: the last driven value).

## Platform

Only Linux x86_64 is supported and tested. The JIT generates x86-64 code
through Cranelift; other platforms and CI are not part of 0.1.0.
