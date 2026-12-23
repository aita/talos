# Changelog

All notable changes to Talos are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Fixed
- A part-select of more than one bit of a variable declared `[0:0]` was an
  error ("reversed"); the bits beyond the variable read as x.
- `` `ifdef `` / `` `ifndef `` / `` `elsif `` with an expression in
  parentheses took it for an undefined macro and silently skipped the text.
  The conditional compilation expressions of IEEE 1800-2023 22.6
  (`` `ifdef (A && !B) ``; `!`, `&&`, `||`, `->`, `<->`) are now evaluated;
  a missing macro name is an error.
- Values written to a `ref` argument by the processes of a `fork ... join` in
  the task were lost. Using a `ref` argument in a `fork ... join_any` or
  `join_none` is now the error it is in IEEE 1800-2017 9.3.2.

- A process in a generate block could not name a clocking block of the
  module (`@(cb)`, `cb.x`).
- `$sampled(a[i])` with an automatic variable `i` (a loop variable) took the
  sampled value of `i` too instead of its current one.
- `%l` printed `work.top` for every instance; it is now the library and
  module of the instance.

### Added
- Checkers (IEEE 1800-2017 clause 17), with instances in modules, generate
  blocks, procedures, other checkers and `bind`.
- Configurations and library map files (IEEE 1800-2017 clause 33):
  `--libmap FILE`, and `--top NAME` with the name of a `config`.
- Features of IEEE 1800-2023: triple-quoted strings; the array method `map`
  and the name of the index method as second iterator argument; tolerance
  ranges `[a +/- b]` and `[a +%- b]`; `default :/ w` in `dist`; `ref static`
  arguments; `type(this)`; override specifiers `:initial`, `:extends` and
  `:final` for methods, constraints and classes; `default` as constructor
  argument (`extends B(default)`, `super.new(default)`); `covergroup extends`;
  bin arrays of real coverpoints with `type_option.real_interval`;
  `weak_reference`; `$timeunit`, `$timeprecision` and `$stacktrace`.
- `talos check --lint`: warnings about legal code that is likely wrong
  (undeclared names, unconnected ports, lost bits, latches, incomplete event
  lists, races between clocked processes, undriven and unused signals); see
  docs/lint.md. `--no-lint RULE`, `--lint-error`, and `// talos lint_off RULE`
  in the source.
- All errors of the source are reported in one run instead of the first one
  only: up to `--max-errors` (default 20) syntax errors, or errors of the
  semantic checks, or of elaboration. Errors that likely follow from another
  one are left out.
- `--wave FILE`: write the waveform of the whole run (VCD or FST) without
  `$dumpvars` in the design; `--wave-scope NAME` and `--wave-depth N` select
  a part of the hierarchy.
- After a run-time error the waveform holds the changes of the last time step.
- Continuous integration (GitHub Actions): the quick regression tests on every
  push, the full ones nightly.
- `--error-exit`: exit status 1 if `$error` was called or an assertion failed.
- Ctrl-C (SIGINT) and SIGTERM end the simulation as `$finish` does: `final`
  blocks run, waveforms and coverage databases are completed, the time and
  the loop that was running are printed; exit status 130 / 143. A second
  signal kills the process.
- Endless loops are run-time errors instead of a hang: a loop whose condition
  nothing in it can change (`while (!done);`, `forever` without a delay), and
  processes waking each other without time advance, after `--max-deltas`
  (default 10000000) delta cycles, naming the processes.
- `$finish` or a run-time error in a loop of a compiled process leaves the
  loop at once.
- Streaming (11.4.14) and bit-stream casts (6.24.3) of unpacked structs
  holding dynamic arrays, queues or associative arrays (associative arrays
  are packed only): member by member, a
  container member element by element; unpacking fills the first dynamic
  member greedily and leaves later ones empty.
- `sort` / `rsort` with a `with` clause on arrays whose elements are
  containers (7.12.2).
- UVM with its DPI-C code: `--uvm-dpi` compiles `src/dpi/uvm_dpi.cc` of the
  UVM sources being compiled (or of `$UVM_HOME`) with the C++ compiler into
  a cached library and loads it, so the backdoor (`uvm_hdl_*`, register
  model `UVM_BACKDOOR`), regular-expression (`uvm_re_match`, `uvm_config_db`
  with `/regex/` scopes) and command-line (`+uvm_set_config_int`, `-f`
  files) helpers work without `-DUVM_NO_DPI`. `contrib/dpi` has
  `vpi_user.h`, `sv_vpi_user.h`, `veriuser.h` and an empty `vcsuser.h`.
- VPI: `vpi_handle_by_name` finds part selects (`r[7:4]`, `r[2+:4]`,
  `r[5-:2]`, also of array elements; `vpiPartSelect` objects that are read,
  written, forced, released and watched), package members and parameters
  (`pkg::name`) and names with a leading `$root.`. VPI routines can be
  called from DPI-C code without a VPI module. `vpi_get_vlog_info` lists the
  arguments of command files (`-f`) in place of the option.
- SDF back-annotation (IEEE 1497) for gate-level timing simulation:
  `INTERCONNECT` and `PORT` delays (at the load port, per receiver and per
  bit), `IOPATH` matched by port selects, edge and `COND` / `CONDELSE`,
  `PATHPULSE`, `DEVICE`, 6- and 12-value delays, `INCREMENT`, rounding to
  the precision of each module, the MTM and scale arguments of
  `$sdf_annotate`, wildcard and escaped `INSTANCE` paths, `SETUP` / `HOLD`
  / `SETUPHOLD` / `RECOVERY` / `REMOVAL` / `RECREM` / `WIDTH` / `PERIOD` /
  `SKEW` / `NOCHANGE` entries with signed limits; the delayed signals of
  negative timing checks are computed again from the annotated limits.
  Unmatched entries are reported with the SDF line. Example:
  `examples/sdf`.
- Specify paths to selected bits of a vector output, `PATHPULSE$` pulse
  limits and `pulsestyle_ondetect`; path delays measured from the source
  transition, with pulse filtering of each output bit.
- `--no-specify` (`-gno-specify`).
- An upward hierarchical reference may name an enclosing module by its
  module name (IEEE 1800-2017 23.8).
- Multiply-clocked sequences and properties (IEEE 1800-2017 16.13): clock
  changes joined by `##1` / `##0`, implications, `and` / `or` / `not` /
  `if` / `until` of differently clocked properties, clock flow through
  operators and out of parentheses (16.13.3), clocks inherited from the
  context, default clocking and clocking blocks, and `.matched` (16.13.5)
  of a sequence of another clock. Such assertions were skipped with a
  note; other sequence operators joining differently clocked operands
  (`intersect`, `##2`, ...) are now rejected as the LRM requires.
- Timing controls in the action blocks of concurrent assertions (16.14.1):
  such an action block runs as a process of its own (each failure or
  success starts one); that of an `expect` statement runs in the waiting
  process.
- Elaboration severity tasks (IEEE 1800-2017 20.11): `$fatal`, `$error`,
  `$warning` and `$info` as module or generate items. `$error` and `$fatal`
  in a generate branch that is built stop elaboration with their message;
  `$warning` and `$info` print it before the simulation starts (parameter
  checks of the PULP common_cells library).
- `bind` directives (23.11): `bind module inst;` binds into every instance
  of the module, `bind module : path, ... inst;` and `bind path inst;` into
  the named instances; a path that names no instance is an error.
- DPI: exported tasks take open array arguments (`int a[]`); C passes the
  svOpenArrayHandle of a running import (IEEE 1800-2017 35.5.6.1). An
  open array with a descending range reaches the formal left to right, as
  for imports. C output printed before a call of an export comes before
  the export's own output.
- JIT: processes calling DPI import tasks, void functions and functions
  with output / inout, array, real or string arguments are compiled (the
  call itself runs in the interpreter); DPI calls look up their thunk and
  scope once instead of at every call (about twice as fast).
- VPI: class properties report their declared types (`vpiIntVar`,
  `vpiByteVar`, `vpiBitVar`, `vpiEnumVar`, ...); array and container
  properties are listed as `vpiArrayVar` with their elements (read, write,
  `vpi_handle_by_index`); `vpiMethods` and `vpiConstraint` iterate the
  methods and constraint blocks of a class (IEEE 1800-2017 37.29, 37.31).
- VPI: processes and statements (`vpiProcess`, `vpiStmt`, statement
  types, lines), `cbStmt` callbacks on statements (the design runs in the
  interpreter once one is registered) and `cbError` (IEEE 1800-2017 38.36).
- Port coercion (IEEE 1800-2017 23.3.3.7): a net port connected through a
  part select or a concatenation port member collapses with the outer net
  (a tran) when the port is driven from the other side; `` `unconnected_drive
  pull0|pull1 `` / `` `nounconnected_drive `` (22.9) pull the unconnected
  input ports of the modules in their region.
- `force` / `release` of elements of unpacked arrays of nets and variables
  (constant indices, whole or through a constant select, also in
  concatenations), in both engines and together with VPI forces; a
  variable index in a force target is reported as an error (10.6.2).
- Generic `interconnect` nets (6.6.8) take the data type of the first port
  they connect, so real, struct and vector values pass through them.
- A `$unit` data object declared after a module in the source is not
  visible in it (3.12.1); the name is an upward hierarchical reference
  there (23.8), also as the receiver of a task or function call.
- `--relaxed-declaration-order` resolves names declared later in the same
  scope: a parameter naming a later parameter, enum constant or type, and a
  later variable hiding an outer type of the same name in `$bits`.
- Constraints: real values and `rand real` variables (IEEE 1800-2023
  18.3, 18.4; also `std::randomize` of real variables), `foreach`
  constraints with several loop variables (multi-dimensional fixed-size
  arrays, packed arrays, arrays of containers), and constraints on the
  elements of multi-dimensional `rand` arrays (one solver variable per
  element).
- Streaming unpack: a `with [range]` item on a dynamic array or queue may
  start at any index, and multi-dimensional unpacked arrays may be one of
  several targets (IEEE 1800-2017 11.4.14.4).
- The JIT compiles processes with tagged union member accesses (the tag
  check reports the interpreter's run-time error) and conditional
  expressions with pattern matching (`v matches tagged Valid .x ? x : 0`).
- Code coverage (IEEE 1800-2017 40.3): statement, toggle and FSM state
  coverage with `--code-coverage` (in the `--coverage` report), or when the
  design asks for them; `$coverage_control`, `$coverage_get_max` and
  `$coverage_get` return real values for `SV_COV_STATEMENT`,
  `SV_COV_TOGGLE` and `SV_COV_FSM_STATE` and use their scope arguments
  (`$root`, an instance, module names; `SV_COV_MODULE` / `SV_COV_HIER`).
  Nothing is instrumented otherwise.
- Language versions (22.14): source read under a 1364 keyword set
  (`` `begin_keywords "1364-2005" ``, `--std 1364-2005`, `-g2005`) reports
  SystemVerilog-only syntax as an error (operators such as `++`, `+=`,
  `::`, casts and `'{`, unbased unsized and time literals, labels after
  `end`, statement labels, declarations in unnamed blocks and in `for`
  loops, unpacked dimensions given by a size); `chandle` is an ordinary
  identifier there.
- Compile-time checks required by IEEE 1800-2017 that were missing: name
  resolution order (use before declaration, names hidden by later local
  declarations, gate and module instance names), zero-time rules for
  functions and final procedures, interface ports and modport directions,
  timing-check arguments, specparams, `null` operands, virtual interface
  restrictions, real casts, assignment-pattern keys, class constants,
  parameterized class scope resolution and interface class inheritance
  conflicts.
- `--relaxed-declaration-order` (iverilog `-gno-strict-declaration`) accepts
  a net, variable or parameter used before its declaration.
- Local variables of sequences and properties (IEEE 1800-2017 16.10) of
  unpacked array, dynamic array, queue, associative array, class handle and
  event types (and structs holding handles), also as local formal
  arguments; every thread has its own copy, and objects referenced only by
  pending assertion threads are kept by the garbage collector. A method of
  a local container in a match item (`q.push_back(x)`) changes the thread's
  copy.
- Sampled value functions (`$past` with ticks and gating, `$rose`, `$fell`,
  `$stable`, `$changed`, `$sampled`) of expressions reading local variables:
  the previous value is the one of the same thread at the previous clock
  tick.
- More of IEEE 1800-2017 16.10: a local variable passed to a sequence whose
  `.triggered` / `.matched` is used, local variables of virtual interface
  type, sampled value functions of local variables with a clocking event of
  their own (`$past(x, 1, , @(posedge c2))`) and of whole unpacked arrays,
  containers and class handles (compared by value), and unpacked arrays,
  containers and class handles as arguments of subroutine calls in match
  items. Match items may be attached to a sequence that can match empty.
- SVA abort operators (`accept_on`, `reject_on`, `sync_accept_on`,
  `sync_reject_on`, 16.12.14) and `case` properties (16.12.16).
- `$assertcontrol` and `$asserton` / `$assertoff` / `$assertkill` /
  ... with `levels` and no list of scopes apply to the levels below the
  scope of the call.
- A continuous assignment or `always_comb` reading `seq.triggered` is
  re-evaluated when the triggered state ends.
- Clocking blocks: edge-qualified skews (`input posedge #1 x`, `output
  negedge y`, 14.4) and `property` / `sequence` declarations (14.3), used
  as `cb.p` in assertions and as `cb.s.triggered` / `@(cb.s)`.
- Name lookup: a type and a value of the same name hide each other by
  scope and declaration order (3.13, 6.18, 23.9), so type names can be
  reused as port, parameter, function, net, variable and instance names;
  upward lookup of tasks and functions (23.8); hierarchical references
  into named blocks and through assertion labels; package `export`;
  nested modules and programs (23.4).
- Ports: explicit and concatenation ports (`.a(x)`, `.b({hi, lo})`), blank
  ordered connections, implicit nets in connections, interface port
  arrays and interfaces declared after their use; `.*` connects only names
  declared before the instance (all names with
  `--relaxed-declaration-order`); a port without a modport connected to a
  modport port keeps its restrictions.
- Typed assignment patterns `T'{...}`, soft packed unions (1800-2023), any
  expression as a timing check condition.
- Checks: duplicate port names, non-constant port defaults, hierarchical
  references to automatic variables, a type used as a value, `.*` with
  nothing to connect.
- Dynamic arrays, queues and associative arrays as members of unpacked
  structs (IEEE 1800-2017 7.2), with value semantics on copy, comparison,
  assignment patterns and `%p`; associative arrays indexed by such structs;
  `s.c.v` through a class handle member.
- Nonblocking assignment of a whole container (`q <= q2;`, `d <= '{...}`).
- Classes extending `mailbox` and `semaphore`; containers, structs and
  class handles as mailbox messages.
- Containers whose element is a fixed-size array of `string`, `event` or
  enum; unpacked arrays of containers as subroutine arguments; equality and
  array methods (`find*`, `reverse`, `with` reductions) on arrays of
  containers; an assignment pattern compared with an array or container
  element (`rq[1] == '{1.0, 2.0}`).

### Changed
- Containers held by members of unpacked structs are changed in place
  (`s.q.push_back(x)`, `s.q[i] = x`, `s.m[k] = v`, also through arrays,
  container elements and class properties) instead of being copied at
  every write: building one element by element takes linear time (20000
  `push_back` calls: 31 s before, 0.1 s now). Copies of the struct stay
  independent.
- A sub-array or slice of a fixed-size unpacked array passed to a `ref`
  argument is an alias of the actual (13.5.2), also across delays in the
  task, rather than copied in and out.
- A size cast of a struct holding containers is an error (it is not an
  integral value).
- Specify blocks (path delays, timing checks, `$sdf_annotate`) are applied
  by default; `--no-specify` turns them off (iverilog's default). Designs
  without specify blocks are not affected.

### Fixed
- JIT: a level-sensitive process that shares an output with another writer
  (a flop model's `always @(notifier) q <= 1'bx;` next to the clocked
  `q <= d`) no longer runs again after every clock edge, undoing the other
  writer's assignments; it runs only when woken, as in the interpreter.
- A static task first called from an automatic function no longer loses its
  arguments and variables when the function returns.
- VPI: `vpi_put_value` with `vpiReleaseFlag` returns the value after the
  release in `value_p` (IEEE 1800-2017 38.34) and reads no value from it.
- A wait on a bit or other expression of a net updated by a delayed
  continuous assignment did not wake when nothing else ran in that time
  slot.
- A bit or part select of a variable, or of a net of a user-defined nettype,
  is an error as the target of `force`/`release`, and any select is an
  error as the target of a procedural `assign`/`deassign` (IEEE 1800-2017
  10.6.1, 10.6.2).
- `string` values have no length limit (IEEE 1800-2017 6.16): strings longer
  than 2048 characters are no longer truncated in assignments, operators,
  methods, formatting, containers, class properties, DPI (`const char*`) and
  VPI (`vpiStringVal`). Strings no longer referenced are reclaimed by the
  garbage collector, and string-heavy code runs much faster.
- VPI: `cbValueChange` reports each change of a variable, also several in
  one process step (a glitch), each with the value it changed to, as vvp
  does; it used to report only the value at the end of the step.
- Names in the body of a `let` that are not formal arguments are resolved
  where the `let` is declared, not where it is used (IEEE 1800-2017 11.12).
- An `output` port declared without a data type is a net (IEEE 1800-2017
  23.2.2.3), so procedural assignments to it are rejected.
- `@(edge x)` waits for a posedge or a negedge (IEEE 1800-2017 9.4.2).
- Automatic variables declared in a block (`automatic int j = i;` in a
  loop of an `initial` or `always`, the block variables of class methods
  and automatic tasks and functions) get a new instance on each entry to
  the block, so the threads of a `fork ... join_none` in that block keep
  the values of their own activation instead of all seeing the last one
  (IEEE 1800-2017 6.21, 9.3.2). The parent's later writes in the same
  activation are still shared with them, an automatic block variable
  without an initializer is reset on each entry, and threads forked by an
  automatic task see the task's final values after it returns.
- `$readmemh` / `$readmemb` / `$writememh` / `$writememb` accept a memory
  named hierarchically (`$readmemh(file, top.ram.mem)`), as test benches
  load firmware; it used to be a run-time error.
- A delay written as a real number in exponent form (`#1e3`) is accepted
  (it was a syntax error).
- VPI: a write scheduled by `vpi_put_value` (`vpiInertialDelay`, which
  cocotb uses) is an update event of its own: the processes it wakes run
  before the next scheduled write, and its value-change callbacks run once
  the active region is empty. Inputs written by a cocotb test together
  with a clock edge now reach `always @*` logic and continuous assignments
  before the edge, as in iverilog (verilog-axis tests read `z` / `x`).
- With `--relaxed-declaration-order`, the type of a port may name a
  localparam declared later in the module body (`input [AW-1:0] a` with
  `localparam AW = ...` in the body, as in ZipCPU); without it the error
  says that the name is used before its declaration.
- Constructs found running the Ibex simple system: a cast with a
  parenthesized size (`(W+1)'(x)`, IEEE 1800-2017 6.24.1); a cast as a
  parameter override value (`#(.P(int'(x)))`); unpacked array parameters
  (`parameter cfg_t C[N] = pkg::Rst`, 6.20.1) with defaults and overrides
  given as array names or patterns; an assignment pattern as an operand
  of `?:` (10.9); named blocks of an `else if`
  generate chain visible from the enclosing scope (27.5); and
  `$value$plusargs` / `$test$plusargs` called as tasks or through
  `void'()`, with a field width in the format (`%0b`).
- Found running the PULP common_cells and verilog-axi test benches: a
  class variable initialized with an interface instance of the module
  (`drv d = new(bus_if);`); a continuous assignment of a function returning
  an unpacked array; procedural writes through a virtual interface are no
  longer counted as drivers of the interface net (a continuous assignment
  to the same net was rejected); `@(posedge clk)` and `wait` on a `ref`
  argument of a task wait for the actual (they never woke up); immediate
  assertions of a multi-bit or real expression pass when it is nonzero and
  known (16.3; they compared it with 1); a reversed constant part-select in
  a branch a constant condition never takes is no longer an error.
- An import of an unknown package is reported at the line of the import
  (it named line 0 of the first source file, e.g. `uvm_pkg.sv:0`).
- JIT: a value deposited by VPI (cocotb) on a net driven by a continuous
  assignment whose source does not change is no longer overwritten at the
  next clock edge (the internal FIFO port of verilog-axi `axi_vfifo`).

## [0.1.0] - 2026-12-19

First release. Platform: Linux x86_64.

### Simulation core
- Event-driven 4-state kernel with active/inactive/NBA/observed regions,
  per-thread automatic frames, timescales and per-module time units.
- Cranelift JIT, on by default: native code for static processes with
  4-state semantics identical to the interpreter (`--no-jit` interprets
  everything), also with VPI modules: a VPI force hands the compiled code
  that writes the forced signal back to the interpreter;
  `--two-state` for a faster 2-state mode; `--jit-report` shows what was
  compiled and why not.
- Command line with subcommands: `talos run` (or `talos FILE...`),
  `check`, `preprocess`, `dpi-header`, `cov merge|report`,
  `help [COMMAND|env]`, `version`; per-command help, `--opt=value`,
  suggestions for misspelled options, exit codes 0/1/2 (see `docs/cli.md`).
  iverilog and Questa spellings (`-s`, `-f`/`-c`, `-y`/`-Y`/`-v`,
  `+incdir+`, `+define+`, `+libext+`, `-sv_lib`, ...) are accepted as aliases.
- Language versions: `--std`, `--std-v` (for `.v` files), iverilog's
  `-g1995` ... `-g2012`, and `` `begin_keywords ``/`` `end_keywords `` for
  IEEE 1364-1995 through 1800-2023 keyword sets.
- Preprocessor with macro arguments and defaults, token pasting and `` `" ``
  escapes.

### Verilog
- Nets and net resolution, drive strengths, gate primitives, UDPs, switch
  primitives (`tran`, MOS, `tranif`, `rtran`) with strength reduction,
  delayed continuous assignments, `defparam`, `force`/`release`, procedural
  `assign`/`deassign`, `%v` strength display.
- Specify blocks with path delays and timing checks (including negative
  limits and delayed signals), `$sdf_annotate` (`--specify`).
- File I/O (`$fscanf`, `$sscanf`, `$fgets`, `$fread`, ...), `$system`,
  `$random` and `$dist_*` compatible with iverilog.

### SystemVerilog
- Packed/unpacked arrays, dynamic arrays, queues, associative arrays,
  streaming operators, strings, structs, enums, packages, interfaces,
  program blocks, virtual interfaces.
- Classes: inheritance, virtual methods, parameterized and nested classes,
  extern methods, interface classes, garbage collection of objects,
  mailbox, semaphore, `process`, events as shareable handles.
- Constrained randomization (`rand`, `randc`, `randomize with`, `inside`,
  `dist`, `solve before`, `std::randomize`), per-process random number
  generators, `--seed`.
- Functional coverage: covergroups, coverpoints, crosses, bins from arrays,
  `with`/`matches`, object-dependent sampling events; text report,
  coverage database save/merge/load and `talos cov merge|report`.
- Concurrent assertions (SVA): sequences, properties, sampled-value
  functions, derivative-based runtime.
- Enough language coverage to elaborate and run the Accellera UVM library
  (uvm-core 2020.3.1).

### Interfaces and tools
- VPI (IEEE 1800 clauses 36-38) with `-M`/`-m`/`--vpi`: callbacks, object
  model, value access, strengths, ports, named events, tasks and
  functions, force/release callbacks, class objects, `vpiStrengthVal` writes,
  value arrays; cocotb integration (`contrib/cocotb`).
- DPI-C: imports, exports (no C compiler needed on x86-64 Linux), context
  scopes, open arrays, time-consuming tasks (also with sized array
  arguments), disable protocol, `svdpi.h` API (`contrib/dpi`),
  `-sv_lib`/`--sv-lib`/`-sv_root`/`-sv_liblist`, `--dpi-header`.
- VCD and FST (`--fst`) waveform output.
- MIPS CPU example with UART test bench (`examples/mips`).
- Developer tasks in Rust (`cargo xtask`, standard library only): `regress`
  (the regression entry point), `sv-tests` and `ivtest` (runners for the
  external suites), `vcd-cmp`, and `mips asm|golden|mkhex` (the MIPS
  example's assembler, ISA reference model and ELF converter). The
  `svdpi.h` functions are implemented in Rust; a small C file remains for
  the variadic VPI and `svdpi.h` entry points.
- Test suites in `tests/` (iverilog/Verilator comparison, SV features, DPI,
  VPI/cocotb, FST, coverage database, UVM) a differential JIT fuzzer
  (`cargo xtask fuzz-jit`) and a differential fuzzer against iverilog
  (`cargo xtask fuzz-ref`, which lists the iverilog deviations it
  excludes);
  `cargo test` and `tests/cli.sh` test the command line.

See `docs/limitations.md` for known limitations.
