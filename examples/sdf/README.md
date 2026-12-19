# SDF back-annotation example

A gate-level netlist of three cells (`netlist.v`) built from a small cell
library with specify blocks (`cells.v`), a testbench (`tb.v`) and an SDF
file (`top_gates.sdf`) with the delays a timing tool would write:

- `IOPATH` delays for every cell (min:typ:max triples for the NAND gate),
- an `INTERCONNECT` delay on the wire from `u_inv2.Y` to `u_ff.D`,
- a `SETUPHOLD` limit for the flip-flop, 1.5 ns instead of the library's
  0.1 ns.

Run it from the repository root, first with the library delays only:

```sh
talos run examples/sdf/cells.v examples/sdf/netlist.v examples/sdf/tb.v
```

```
   0.000 ns  a=0 b=0  y=x  q=x
   0.190 ns  a=0 b=0  y=1  q=x
   5.200 ns  a=0 b=0  y=1  q=1
  12.000 ns  a=1 b=1  y=1  q=1
  12.170 ns  a=1 b=1  y=0  q=1
  15.250 ns  a=1 b=1  y=0  q=0
  23.000 ns  a=1 b=0  y=0  q=0
  23.210 ns  a=1 b=0  y=1  q=0
  25.200 ns  a=1 b=0  y=1  q=1
```

then with the SDF file (`-DSDF` makes the testbench call `$sdf_annotate`):

```sh
talos run -DSDF examples/sdf/cells.v examples/sdf/netlist.v examples/sdf/tb.v
```

```
   0.000 ns  a=0 b=0  y=x  q=x
   0.620 ns  a=0 b=0  y=1  q=x
   5.400 ns  a=0 b=0  y=1  q=1
  12.000 ns  a=1 b=1  y=1  q=1
  12.570 ns  a=1 b=1  y=0  q=1
  15.450 ns  a=1 b=1  y=0  q=0
  23.000 ns  a=1 b=0  y=0  q=0
  23.620 ns  a=1 b=0  y=1  q=0
examples/sdf/cells.v:29: Timing violation in tb.dut.u_ff: $setuphold (setup) at 25000ps: interval 1180ps < limit 1500ps
  25.400 ns  a=1 b=0  y=1  q=x
```

The annotated delays move every edge of `y` and `q`. The change of `b`
at 23 ns now reaches the flip-flop's `D` input (through the interconnect
delay) 1.18 ns before the clock edge at 25 ns, less than the annotated
setup limit: the timing check reports the violation and toggles its
notifier, and the cell model sets `Q` to x.

`-Tmin` / `-Tmax` (`--delay-select`) pick the other values of the
min:typ:max triples, as does the fifth argument of `$sdf_annotate`
(`"MINIMUM"`, `"TYPICAL"`, `"MAXIMUM"`). `--no-specify` ignores the
specify blocks and the SDF file: every cell then has zero delay.
