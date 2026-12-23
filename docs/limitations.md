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
  value per continuous driver, in elaboration order. The standard passes it
  values of the nettype's whole data type and does not define a driver of
  part of the net; Talos passes such a driver's value with its other bits
  at the data type's default initial value.
- **Code coverage models** (40.3): the LRM leaves the statement, toggle and
  FSM state coverage models to the tool; Talos's are described in
  `src/codecov.rs` (statements of the procedures and module subroutines;
  toggles of the bits of integral variables and nets, not of unpacked
  arrays; state variables recognised from `case` statements). Every
  instance is instrumented, so `SV_COV_PARTIAL` is never returned. For
  covergroups (functional coverage) `$coverage_control` still applies to
  every covergroup instance whatever its scope arguments. Code coverage is
  in the `--coverage` report but not in coverage databases.
- **Container elements passed by reference are copied.** A sub-array or
  slice of a fixed-size unpacked array passed to a `ref` argument is an
  alias of its elements, but an element of a dynamic array, queue or
  associative array (`ref int x` bound to `q[i]`, or `ref int f[4]` bound
  to an element of `int q[$][4]`) is copied in when the call starts and
  out when it returns, so writes through the formal are not seen by other
  processes until then, and the element is not followed when the
  container is resized meanwhile (7.10.3, 13.5.2). So is a sub-array or
  slice whose elements are not in the formal's storage order (a formal
  declared `[0:2]` bound to a slice of an array declared `[7:0]`, or the
  reverse), a part of an array that is a class property or a struct
  member, and one whose index is out of range when the call starts.
- **Array methods on multi-dimensional fixed-size arrays** are not
  supported. (On arrays whose elements are containers, the methods that
  compare elements need a `with` clause, as 7.12 requires: containers have
  no relational operators.)
- **Streaming of containers of structs holding containers**: a queue,
  dynamic array or associative array whose elements are structs holding
  containers cannot be streamed (a struct holding containers can, member
  by member).
- **Concurrent assertions**: these SVA features are skipped with a note
  (`concurrent assertion ignored: ...`) rather than checked: the local
  variable arguments of `.triggered` / `.matched` described below, and
  sampled value functions of local variables (`$past(v)` of a local
  variable `v`) in a multiply-clocked sequence or property.
- **Multiply-clocked properties** (16.13, 16.16.1): an assertion whose
  property has several semantic leading clocks (`(@(c1) p) and (@(c2) q)`)
  and no clock from its context (procedural code or default clocking)
  starts an attempt at every tick of any of them, each operand being
  checked from the first tick of its own clock at or after the start (the
  formal semantics with an attempt at every time step; the LRM does not
  say when such attempts start). With a clock from the context, attempts
  start at its ticks. A property whose unclocked leading part has no clock
  from the context takes the first clocking event it contains (as in
  `req |-> s` with a clocked sequence `s`), as other tools do. Ticks of
  different clocks in one time step are coincident when they happen before
  the same Observed region; a clock that ticks after it (driven from a
  program block or an action block) ticks in a later step of the time
  step, so `##1` can reach it.
- **Checkers** (17): free variables (`rand`) get random values, the
  non-constant ones new values at every clock of the checker; they are not
  chosen so that the assumptions of the checker hold, and an `assume` about
  a free variable is an error. Arrays of checker instances, automatic
  variables as actual arguments, and sequences or properties with local
  variables as actual arguments are errors. An immediate assertion of a
  checker in procedural code is checked like one of a module, whether or
  not the procedure reaches the instance.
- **Configurations** (33): a configuration is used only when `--top` names
  it. A library map assigns files to libraries but does not add them to the
  design: they are given on the command line (or found with `-y` / `-v`).
  Without a configuration an instance gets the module of the first library
  of the map that has one; `work`, unless declared, comes last. Packages are
  not in a library.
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
- **Constraint solving**: real values in constraints and `rand real`
  variables follow IEEE 1800-2023 (1800-2017 allows only integral types);
  a `rand real` variable is drawn uniformly from the interval its
  constraints give, and `dist` on real values, real elements of arrays and
  `randc real` are not supported. The `default` item of a `dist` (1800-2023)
  needs an expression of at most 126 bits. The solver is not guaranteed to produce
  the same sequences as other simulators; randomization is deterministic
  for a given `--seed`.
- **Streaming unpack with `with [range]`** (11.4.14.4): a dynamic array or
  queue target is resized to end with the range (`q with [2:3]` leaves
  `q` with 4 elements, the first two kept); the standard only says that it
  is resized to accommodate the range.
- **IEEE 1800-2023**: `$stacktrace` gives the scope and source line of the
  call only, not the callers. `[a +%- b]` with a negative `a` has its bounds
  swapped, so that the range is not empty. An object that only
  `weak_reference`s refer to stays available until the next garbage
  collection, whose time is not specified; `weak_reference` is known to a
  compilation that does not declare a class of that name. A `ref static`
  actual cannot be a variable that is forced at the time of the call. The bins
  of a real bin array are half-open intervals (the last one holds its upper
  bound), named `b[lo:hi]`.
- **`unique` / `priority` violations** (12.4.2, 12.5.3) are reported as
  warnings (`'unique if' statement violated ...`) when the process
  resumes or at the end of the time step, like deferred assertions, and the
  simulation continues.
- **Tagged unions** (7.3.2, 11.9) use the packed layout also when unpacked
  (tag in the most significant bits, the member right-justified, zero
  padding written by `tagged` expressions); the standard defines the layout
  of packed tagged unions only. Reading or writing a member that is not the
  current one is a run-time error that ends the simulation (the LRM gives
  no value for it). `%p` prints a tagged union as `tagged member value`.
  A conditional expression with pattern matching whose matched expressions
  call functions is evaluated by the interpreter.
- **Virtual interface accesses** are elaborated once for every instance of
  the interface that exists at that point. A class method or subroutine
  that accesses a virtual interface member and is elaborated before a
  later instance of that interface (for example a class declared in a
  generate loop whose later iterations instantiate the interface, as in the
  common_cells `stream_omega_net` and `stream_xbar` test benches) is
  rejected with `virtual interface access elaborated before all instances
  of interface ...`; declaring the interface instances earlier avoids it.
- **Timing (specify blocks and SDF)**: some details of iverilog's
  delayed-signal model (31.9) differ: `$width` and other checks of a
  signal that has a delayed copy use the raw signal; drive strengths do not
  pass through INTERCONNECT / PORT delays; `$countdrivers` does not count
  the driver of a delayed net. `showcancelled` is accepted and ignored.
- **`` `__LINE__ `` in a multi-line macro call**: the standard does not say
  which line it is; Talos reports the line of the closing parenthesis, as
  iverilog and Verilator do.

## UVM

UVM (Accellera uvm-core 2020.3.1) elaborates and runs the test benches in
`tests/uvm`, which cover the core features (components, phasing, factory,
objections, TLM, sequences, a register model with front and back door,
`uvm_config_db` with globs and regular expressions, command-line settings).
Advanced features beyond these are untested.

- UVM's own DPI-C code (`src/dpi/uvm_dpi.cc`) is compiled and loaded with
  `--uvm-dpi` (needs a C++ compiler, `$CXX` or `c++`), or by hand with
  `c++ -shared -fPIC -DVCS -Icontrib/dpi $UVM_HOME/src/dpi/uvm_dpi.cc` and
  `--sv-lib`. Without it, compile UVM with `-DUVM_NO_DPI`, which removes the
  regular-expression and backdoor (`uvm_hdl_*`) helpers.
- UVM selects its HDL access code by simulator; Talos uses the generic VPI
  version UVM ships for VCS (`-DVCS`; `vcsuser.h` is an empty header in
  `contrib/dpi`). That code expects `vpi_put_value(..., vpiReleaseFlag)` to
  write the released value into the caller's buffer of the full signal
  width, while IEEE 1800-2017 38.34 only says that the value is returned in
  `value_p` like `vpi_get_value` (Talos, like Icarus Verilog, sets the
  `s_vpi_value` to a buffer of its own). So `uvm_hdl_release_and_read`
  returns the value passed to it; read the signal with `uvm_hdl_read` after
  `uvm_hdl_release` instead.
- HDL paths name variables and nets, elements of unpacked arrays and bit or
  part selects of them (`top.u.r[7:4]`, `top.u.r[2+:4]`, `top.u.mem[3][1]`);
  members of structures and unions are not reachable by name. The polling
  package of UVM (`uvm_hdl_polling`) is untested.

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
- `vpi_handle_by_name` takes full names with element indices and bit or
  part selects (`[l:r]` in the declared direction, `[b+:w]`, `[b-:w]`;
  objects of type `vpiPartSelect`), package members (`pkg::name` or
  `pkg.name`, parameters included) and a leading `$root.`. VPI routines can
  be called from DPI-C code as soon as a DPI library is loaded
  (`vpi_user.h` and `sv_vpi_user.h` are in `contrib/dpi`).
- Forced elements of unpacked arrays keep the forced bits against writes
  until released; like other variables they keep their value after a
  release until the next write (nets of an array: the last driven value).
  A procedural `force` / `release` of an element names it with constant
  indices: IEEE 1800-2017 10.6.2 allows only constant bit and part selects
  in force targets, and Talos (like iverilog) rejects variable indices.

## Platform

Only Linux x86_64 is supported and tested. The JIT generates x86-64 code
through Cranelift; other platforms and CI are not part of 0.1.0.
