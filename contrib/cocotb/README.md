# VPI and cocotb with Talos

Talos implements the Verilog Procedural Interface (IEEE 1800 clauses 36-38)
closely enough to run cocotb through cocotb's generic (Icarus) VPI library,
and to load ordinary VPI modules the way `vvp` does.

## Loading VPI modules

```
talos run -M DIR -m MODULE design.sv        # like vvp: DIR/MODULE.vpi or DIR/MODULE.so
talos run --vpi path/to/lib.so design.sv    # runs vlog_startup_routines
talos run --vpi path/to/lib.so:entry ...    # calls entry() instead
```

`-M` may be repeated; `-m` searches the `-M` directories, then the current
directory, then the path as given (`.vpi` and `.so` suffixes are tried).
The `talos` binary exports all `vpi_*` symbols (it is linked with
`-rdynamic`), so modules resolve them against the running simulator.
VPI works with the JIT (the default engine, also `--two-state`) and with
the interpreter (`--no-jit`). A VPI force hands the compiled code that writes
the forced signal back to the interpreter for the rest of the run.

Related options useful for test benches:

- `-P NAME=VALUE` overrides a top-level parameter (`8`, `0x1f`, `8'hff`,
  `1.5`, `"str"`).
- `--timescale U/P` or `+timescale+U/P` sets the default timescale.
- Arguments after the source files (`+plusargs`) are visible through
  `vpi_get_vlog_info` and `$test$plusargs`/`$value$plusargs`.

Writing a VPI module needs a `vpi_user.h`; Talos does not ship one, the one
from Icarus Verilog (`iverilog-vpi --cflags`) or the IEEE header works.

### What is implemented

- Callbacks: `cbStartOfSimulation`, `cbEndOfSimulation`, `cbValueChange`
  (any value format, `cbData->value` / `time` filled in), `cbReadWriteSynch`,
  `cbReadOnlySynch`, `cbNextSimTime`, `cbAfterDelay`, `cbAtStartOfSimTime`;
  `vpi_remove_cb`, `vpi_get_cb_info`.
- System tasks/functions: `vpi_register_systf` (calltf, compiletf, sizetf;
  `vpiSysTfCall`, `vpiArgument`, `vpi_put_value` on the call for the
  return value), `vpi_get_systf_info`, `vpi_iterate(vpiUserSystf, NULL)`.
- Object model: `vpi_handle_by_name` (full or scope-relative names, `x[i]`),
  `vpi_handle_by_index`, `vpi_handle_by_multi_index`, `vpi_handle`
  (`vpiScope`, `vpiModule`, `vpiParent`, `vpiLeftRange`, `vpiRightRange`,
  `vpiIndex`), `vpi_iterate`/`vpi_scan` for modules, generate scopes
  (`vpiInternalScope`), nets, regs, variables, arrays and their elements,
  `vpiRange`, `vpiBit`, parameters (including genvars of generate loops).
- Properties: `vpi_get`/`vpi_get64`/`vpi_get_str` for type, size,
  signedness, vector/scalar, array, direction, ports, local params,
  top module, constant type, timeunit/precision, names, definition name, file.
- Values: `vpi_get_value`/`vpi_put_value` with binary, octal, hex, decimal
  string, scalar, int, real, string, vector, time, object-type and
  suppress formats; put flags `vpiNoDelay`, `vpiInertialDelay` (NBA region),
  `vpiTransportDelay`/`vpiPureTransportDelay` with a delay, `vpiForceFlag`
  and `vpiReleaseFlag`. Writes wake sensitive processes in both engines.
  Each scheduled write (`vpiInertialDelay`, ...) is an update of its own:
  the processes it wakes run before the next scheduled write is applied,
  and its `cbValueChange` callbacks run once the active region is empty,
  so inputs written together with a clock edge (as cocotb does) have
  reached the logic they feed when the edge and its callbacks happen.
- Misc: `vpi_get_time` (sim and scaled real time), `vpi_control`
  (`vpiStop` and `vpiFinish` end the simulation; `vpiReset` is refused), `vpi_chk_error`,
  `vpi_free_object`, `vpi_release_handle`, `vpi_compare_objects`,
  `vpi_get_vlog_info` (product `Talos`), `vpi_printf`, `vpi_vprintf`,
  `vpi_mcd_*`, `vpi_flush`, `vpi_put_userdata`/`vpi_get_userdata`.

### Known gaps

See also `docs/limitations.md`.

- Class objects, packages and interfaces' contents beyond variables are not
  exposed as VPI objects.
- Forcing individual elements of unpacked arrays is not supported.
- `cbValueChange` reports the value at the end of each process step, so a
  glitch inside one process step is not reported.
- `vpi_put_value` ignores strength, the `vpiShortIntVal`, `vpiLongIntVal`
  and `vpiRawTwoStateVal` formats are not implemented, and `cbStmt` is
  accepted but never called. `compiletf` runs at the first call of the task.

## cocotb

Talos uses cocotb's Icarus VPI library (`libcocotbvpi_icarus.so`), so any
cocotb version that supports Icarus works. Tested with cocotb 2.1.

### Makefiles

Either install the simulator makefile into cocotb once:

```
contrib/cocotb/install.sh          # copies Makefile.talos next to Makefile.icarus
```

and use the standard flow with `SIM=talos`:

```make
SIM ?= talos
TOPLEVEL_LANG = verilog
VERILOG_SOURCES = $(PWD)/dut.sv
COCOTB_TOPLEVEL = dut
COCOTB_TEST_MODULES = test_dut
include $(shell cocotb-config --makefiles)/Makefile.sim
```

or, without touching the cocotb installation, include
`contrib/cocotb/Makefile.talos` instead of `Makefile.sim`.
`TALOS` selects the binary (default: `talos` in `PATH`) and
`TALOS_FLAGS` passes options, e.g. `make TALOS_FLAGS=--two-state`.
`WAVES=1` writes a VCD of the toplevel.

### Python runner

```python
import sys
sys.path.insert(0, "path/to/talos/contrib/cocotb")
import talos_runner                      # registers "talos" with cocotb_tools.runner
from cocotb_tools.runner import get_runner

r = get_runner("talos")
r.build(sources=["dut.sv"], hdl_toplevel="dut", parameters={"W": 8})
r.test(hdl_toplevel="dut", test_module="test_dut")
```

`TALOS` and `TALOS_FLAGS` are honored here too (or pass `build_args` /
`test_args`).

## Tests

`tests/run_vpi.sh` runs the C VPI tests (`tests/vpi/*_vpi.c`, compared
against `vvp` or `.expect` files) with the JIT, `--no-jit` and
`--two-state`, and the cocotb tests in `tests/vpi/cocotb` on Icarus
(when installed) and on Talos with and without the JIT, checking that the
per-test results and simulation times agree.
