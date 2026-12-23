# Lint

`talos check --lint FILES...` elaborates the design and warns about legal code
that is likely wrong:

```
$ talos check --lint fifo.sv
fifo.sv:12: warning: full is not assigned on every path of combinational logic: it keeps its old value (a latch) [latch]
ok: 9 variables, 4 processes, 0 functions
1 warning
```

The warnings go to stderr. With `--lint-error` the exit status is 1 if there
is one.

| Rule | Reports |
|---|---|
| `implicit-net` | a name that is not declared becomes a 1-bit net |
| `port-unconnected` | an input port is left out of the connections of an instance |
| `width` | an assignment or port connection loses upper bits |
| `latch` | combinational logic (`always_comb`, `always @*`) keeps the old value of a variable on some path |
| `sensitivity` | a signal read by combinational logic is missing in its event list |
| `blocking-race` | a blocking assignment in clocked logic to a variable that another process of the same clock edge reads |
| `nonblocking-comb` | a nonblocking assignment in combinational logic |
| `undriven` | a signal is read but never assigned |
| `unused` | a signal is declared but not used |

## Turning rules off

- `--no-lint RULE,...` for the whole run.
- A comment on the line of the warning, or alone on the line above it:

```systemverilog
assign low = sum;  // talos lint_off width
// talos lint_off
assign dbg = sum;
```

  Without a rule name the comment turns off all of them. It has to be written
  in the file itself; it has no effect inside a macro definition.
- `port-unconnected`: an explicitly empty connection `.en()` is not reported.

## What is not reported

A rule that cannot decide says nothing:

- `width` counts the bits a value needs, not the width the standard gives the
  expression: `q <= q + 1` and `q <= 0` are fine for any `q`. Values of `int`
  and `integer` variables, results of `int` functions and shifts to the right
  by a variable are not reported.
- `undriven` takes a signal passed by reference or to a system task that may
  write it (`$readmemh`, `$sscanf` ...) as assigned.
- `latch` takes a `unique` or `priority` case as complete, and a case over an
  enum variable as complete when every member has an item. An assignment of
  some bits of a variable counts as an assignment of it; arrays are not
  checked.
- `sensitivity`, `latch` and `nonblocking-comb` skip processes that call
  system tasks such as `$display`.
- Only the elaborated design is checked: branches of a generate construct that
  are not taken, and modules that are not instantiated, are not.
