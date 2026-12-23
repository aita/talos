#!/bin/bash
# Command-line interface: commands, per-command help, option aliases,
# --opt=VALUE, `talos FILE` shorthand, error messages and exit codes.
cd "$(dirname "$0")/.."
ROOT=$(pwd)
TALOS=${TALOS:-./target/release/talos}
case "$TALOS" in /*) ;; *) TALOS=$ROOT/$TALOS ;; esac
OUT=${OUT:-/tmp/talos-cli}; rm -rf "$OUT"; mkdir -p "$OUT/inc"; cd "$OUT"
pass=0; fail=0; failed=()
ok() { pass=$((pass+1)); }
bad() { fail=$((fail+1)); failed+=("$1"); }

# expect NAME CODE PATTERN CMD...: exit status CODE, PATTERN (grep -E) in
# stdout+stderr (an empty PATTERN matches anything)
expect() {
  local name=$1 code=$2 pat=$3; shift 3
  "$@" > out.txt 2>&1; local rc=$?
  if [ $rc -ne $code ]; then bad "$name (exit $rc, want $code)"; sed 's/^/    /' out.txt | head -5; return; fi
  if [ -n "$pat" ] && ! grep -qE -- "$pat" out.txt; then bad "$name (no /$pat/)"; sed 's/^/    /' out.txt | head -5; return; fi
  ok
}
# same NAME CMD1 -- CMD2: both print the same and exit the same
same() {
  local name=$1; shift
  local a=() b=()
  while [ "$1" != "--" ]; do a+=("$1"); shift; done; shift; b=("$@")
  "${a[@]}" > a.txt 2>&1; local ra=$?
  "${b[@]}" > b.txt 2>&1; local rb=$?
  if [ $ra = $rb ] && diff -q a.txt b.txt > /dev/null; then ok; else bad "$name"; diff a.txt b.txt | head -5; fi
}

cat > t.sv <<'SV'
`timescale 1ns/1ps
module t #(parameter P = 1);
  initial begin
`ifdef FOO
    $display("FOO=%0d", `FOO);
`endif
`include "inc.svh"
    $display("P=%0d INC=%0d", P, `INC);
    if ($test$plusargs("hello")) $display("hello plusarg");
    #5 $display("t=%0t", $time);
  end
endmodule
SV
echo '`define INC 7' > inc/inc.svh
cat > pa.sv <<'SV'
module p;
  reg [7:0] a, b, c, d; reg [15:0] h; reg signed [31:0] n;
  initial begin
    a = 0; b = 0;
    $display("%0d %b", $value$plusargs("a=%d", a), a);
    $display("%0d %b", $value$plusargs("b=%d", b), b);
    $display("%0d", $value$plusargs("c=%d", c));
    $display("%0d", c);
    $display("%0d %h", $value$plusargs("h=%h", h), h);
    $display("%0d %0d", $value$plusargs("n=%d", n), n);
  end
endmodule
SV
cat > fatal.sv <<'SV'
module f; initial begin $display("before"); $fatal(1, "stop here"); $display("after"); end endmodule
SV
cat > err.sv <<'SV'
module e; initial begin $display("x"); $error("reported"); end endmodule
SV
cat > bad.sv <<'SV'
module b; initial begin $display("x") end endmodule
SV
cat > dpi.sv <<'SV'
module d; import "DPI-C" function int add(input int a, input int b); initial $display("%0d", add(1, 2)); endmodule
SV
cat > cmd.f <<'F'
// a command file
# include directory
-I inc
+define+FOO=3
F

# ---------------------------------------------------------------- help
expect "talos --help" 0 'talos run \[OPTIONS\] FILES' $TALOS --help
expect "talos -h" 0 'Exit status' $TALOS -h
expect "talos help" 0 'talos dpi-header' $TALOS help
expect "talos (no args)" 2 'Usage:' $TALOS
for c in run check preprocess dpi-header; do
  expect "$c --help" 0 "Usage: talos $c" $TALOS $c --help
  expect "$c -h" 0 "Usage: talos $c" $TALOS $c -h
  same "help $c" $TALOS help $c -- $TALOS $c --help
done
expect "run --help: groups" 0 '^Engine:' $TALOS run --help
for h in '^Input:' '^Simulation:' '^Waveforms:' '^Timing:' '^Coverage:' '^VPI:' '^DPI:' '^Compatibility aliases' '--two-state' '--vpi-dir' '-sv_lib' '^Exit status'; do
  expect "run --help has $h" 0 "$h" $TALOS run --help
done
# per-command help lists only the command's options
$TALOS check --help > h.txt; if grep -qE -- '--jit|--vpi|--coverage' h.txt; then bad "check --help lists run-only options"; else ok; fi
$TALOS preprocess --help > h.txt; if grep -qE -- '--top|--jit|--sv-lib' h.txt; then bad "preprocess --help lists other options"; else ok; fi
expect "preprocess --help: --output" 0 '--output FILE' $TALOS preprocess --help
expect "cov --help" 0 'talos cov merge' $TALOS cov --help
expect "help cov" 0 'talos cov report' $TALOS help cov
expect "help env" 0 'TALOS_JIT_PERFMAP' $TALOS help env
expect "help env: TALOS_PP" 0 'TALOS_PP' $TALOS help env
expect "help unknown" 2 "no help on 'nope'" $TALOS help nope
# lines fit in 80 columns
for c in "--help" "run --help" "check --help" "preprocess --help" "dpi-header --help" "cov --help" "help env"; do
  if $TALOS $c | awk 'length > 79 { exit 1 }'; then ok; else bad "talos $c: line over 79 columns"; fi
done

# ------------------------------------------------------------- version
expect "version" 0 '^talos [0-9]' $TALOS version
same "--version" $TALOS version -- $TALOS --version
same "-V" $TALOS version -- $TALOS -V

# ------------------------------------------------------------ commands
expect "run" 0 'P=1 INC=7' $TALOS run -I inc t.sv
expect "run: plusarg" 0 'hello plusarg' $TALOS run -I inc t.sv +hello
# $value$plusargs: a value of only underscores has no digit (x); underscores are separators
expect "plusargs: %d of underscores" 0 '^1 xxxxxxxx$' $TALOS run pa.sv +a=_ +b=__ +c=1_0 +h=ff_ff +n=-1_2
expect "plusargs: %d with separators" 0 '^10$' $TALOS run pa.sv +a=_ +b=__ +c=1_0 +h=ff_ff +n=-1_2
expect "plusargs: hex" 0 '^1 ffff$' $TALOS run pa.sv +a=1 +b=2 +c=3 +h=ff_ff +n=-1_2
expect "plusargs: negative" 0 '^1 -12$' $TALOS run pa.sv +a=1 +b=2 +c=3 +h=ff_ff +n=-1_2
same "talos FILE = talos run FILE" $TALOS run -I inc t.sv -- $TALOS t.sv -I inc
same "talos -OPT FILE = talos run" $TALOS run -I inc --jit t.sv -- $TALOS -I inc --jit t.sv
expect "unknown command" 2 "unknown command 'frob'" $TALOS frob
expect "unknown command: suggestion" 2 "did you mean 'run'" $TALOS rnu t.sv
expect "check" 0 '^ok: ' $TALOS check -I inc t.sv
expect "check: syntax error" 1 'syntax error' $TALOS check bad.sv
expect "check accepts run options" 0 '^ok: ' $TALOS check -I inc --jit --seed 3 --max-time 9 t.sv
printf 'package p; int x; endpackage\nclass C; rand int a; constraint c { a > 0; } function void f(); a = 1; endfunction endclass\n' > nomod.sv
printf 'class C; function void f(); a = 1; endfunction endclass\n' > nomod_bad.sv
expect "check: classes and packages only" 0 '^ok: ' $TALOS check nomod.sv
expect "check: classes only, error found" 1 'undeclared' $TALOS check nomod_bad.sv
printf 'package q; function int g(); return undeclared_v; endfunction endpackage\nfunction int f(); return 1; endfunction\n' > nomod_fn_bad.sv
expect "check: package function, error found" 1 'undeclared' $TALOS check nomod_fn_bad.sv
expect "run: no top-level module" 1 'no top-level module' $TALOS run nomod.sv
printf 'module m; parameter P = 1:2:3; initial $display("P=%%0d", P); endmodule\n' > mtm.sv
expect "-Tmax selects the maximum" 0 'P=3' $TALOS run -Tmax mtm.sv
same "-Tmin = --delay-select min" $TALOS run -Tmin mtm.sv -- $TALOS run --delay-select min mtm.sv
expect "--delay-select: bad value" 2 'bad --delay-select value' $TALOS run --delay-select foo mtm.sv
expect "preprocess" 0 '^`line 2 "t.sv" 0' $TALOS preprocess -I inc -DFOO=5 t.sv
expect "preprocess: macro" 0 'FOO=%0d" , 5' $TALOS preprocess -I inc -DFOO=5 t.sv
expect "preprocess: timescale" 0 '^`timescale 1ns/1ps' $TALOS preprocess -I inc t.sv
expect "preprocess -o" 0 '' $TALOS preprocess -I inc -DFOO=5 t.sv -o pp.sv
# the preprocessed source simulates the same
same "preprocessed source runs the same" $TALOS run -I inc -DFOO=5 t.sv -- $TALOS run pp.sv
same "-E = preprocess" $TALOS preprocess -I inc t.sv -- $TALOS run -E -I inc t.sv
expect "dpi-header" 0 'extern int add\(int a, int b\);' $TALOS dpi-header dpi.sv
expect "dpi-header -o" 0 '' $TALOS dpi-header dpi.sv -o d1.h
$TALOS check --dpi-header d2.h dpi.sv > /dev/null 2>&1
$TALOS check -dpiheader d3.h dpi.sv > /dev/null 2>&1
if cmp -s d1.h d2.h && cmp -s d1.h d3.h && grep -q 'extern int add' d1.h; then ok; else bad "dpi-header = check --dpi-header = -dpiheader"; fi

# ------------------------------------------------- aliases, --opt=VALUE
ref() { $TALOS run -I inc --define FOO=3 --param P=4 t.sv; }
ref > ref.txt 2>&1
alias_ok() { # NAME ARGS...: same output as ref
  local name=$1; shift
  $TALOS run "$@" > a.txt 2>&1 && diff -q ref.txt a.txt > /dev/null && ok || { bad "alias: $name"; diff ref.txt a.txt | head -4; }
}
alias_ok "-I DIR -D N=V -P N=V" -I inc -D FOO=3 -P P=4 t.sv
alias_ok "attached -IDIR -DN=V -PN=V" -Iinc -DFOO=3 -PP=4 t.sv
alias_ok "--opt=VALUE" --include=inc --define=FOO=3 --param=P=4 t.sv
alias_ok "+incdir+ +define+" +incdir+inc +define+FOO=3 -P P=4 t.sv
alias_ok "-f FILE" -f cmd.f -P P=4 t.sv
alias_ok "-c FILE" -c cmd.f -P P=4 t.sv
alias_ok "--file=FILE" --file=cmd.f --param P=4 t.sv
for top in "--top t" "-s t" "-st" "--top=t"; do alias_ok "$top" -I inc -D FOO=3 -P P=4 $top t.sv; done
alias_ok "iverilog -g2012 -Wall -o x" -g2012 -Wall -o ignored.out -I inc -D FOO=3 -P P=4 t.sv
alias_ok "-- ends options" -I inc -D FOO=3 -P P=4 -- t.sv
alias_ok "--define_with_underscore" --define FOO=3 --include inc --param P=4 t.sv
# --max-time / --seed both forms
same "--max-time T = --max-time=T" $TALOS run -I inc --max-time 3 t.sv -- $TALOS run -I inc --max-time=3 t.sv
expect "--max-time stops" 0 '' $TALOS run -I inc --max-time 3 t.sv
if grep -q 't=' out.txt; then bad "--max-time 3 did not stop"; else ok; fi
same "--seed N = +ntb_random_seed=N" $TALOS run -I inc --seed 5 t.sv -- $TALOS run -I inc +ntb_random_seed=5 t.sv
same "--timescale = +timescale+" $TALOS check --timescale=1ns/1ps fatal.sv -- $TALOS check +timescale+1ns/1ps fatal.sv
same "--two-state = --jit --two-state" $TALOS run --two-state -I inc t.sv -- $TALOS run --jit --two-state -I inc t.sv
same "default engine = --jit" $TALOS run -I inc t.sv -- $TALOS run --jit -I inc t.sv
same "--no-jit = --interp" $TALOS run --no-jit -I inc t.sv -- $TALOS run --interp -I inc t.sv
same "--no-jit: same output" $TALOS run --no-jit -I inc t.sv -- $TALOS run -I inc t.sv
expect "--no-jit --two-state" 2 '--two-state needs the JIT' $TALOS run --no-jit --two-state -I inc t.sv
expect "--no-jit --jit-report" 2 '--jit-report needs the JIT' $TALOS run --jit-report --no-jit -I inc t.sv
expect "--no-jit --jit: last wins" 0 '^jit: ' $TALOS run --no-jit --jit --jit-report -I inc t.sv
expect "--two-state: no warning" 0 '' $TALOS run --two-state -I inc t.sv
if grep -q warning out.txt; then bad "--two-state warns"; else ok; fi
same "-fst = --fst" $TALOS run -fst -I inc t.sv -- $TALOS run --fst -I inc t.sv
same "-gspecify = --specify" $TALOS check -gspecify t.sv -I inc -- $TALOS check --specify t.sv -I inc
cat > spec.sv <<'SV'
module cell(input a, output y);
  assign y = a;
  specify (a => y) = 3; endspecify
endmodule
module top;
  reg a = 0; wire y;
  cell c(a, y);
  initial begin #10 a = 1; #10 $finish; end
  always @(y) if ($time > 0) $display("%0t y=%b", $time, y);
endmodule
SV
expect "specify blocks apply by default" 0 '^13 y=1$' $TALOS run spec.sv
same "default = --specify" $TALOS run spec.sv -- $TALOS run --specify spec.sv
expect "--no-specify: zero-delay paths" 0 '^10 y=1$' $TALOS run --no-specify spec.sv
same "-gno-specify = --no-specify" $TALOS run -gno-specify spec.sv -- $TALOS run --no-specify spec.sv
expect "--no-specify -gspecify: last wins" 0 '^13 y=1$' $TALOS run --no-specify -gspecify spec.sv
ex="$ROOT/examples/sdf"
expect "examples/sdf: no SDF" 0 '^  25.200 ns  a=1 b=0  y=1  q=1$' $TALOS run $ex/cells.v $ex/netlist.v $ex/tb.v
expect "examples/sdf: SDF setup violation" 0 'Timing violation in tb.dut.u_ff: \$setuphold \(setup\) at 25000ps' sh -c "cd '$ROOT' && exec '$TALOS' run -DSDF examples/sdf/cells.v examples/sdf/netlist.v examples/sdf/tb.v"
expect "-sv_lib missing" 1 'cannot find DPI library nolib' $TALOS run -sv_lib nolib dpi.sv
expect "--sv_lib missing" 1 'cannot find DPI library nolib' $TALOS run --sv_lib nolib dpi.sv
expect "--sv-lib=missing" 1 'cannot find DPI library nolib' $TALOS run --sv-lib=nolib dpi.sv
expect "-sv_lib=missing" 1 'cannot find DPI library nolib' $TALOS run -sv_lib=nolib dpi.sv
expect "-m missing" 1 'cannot find VPI module nomod' $TALOS run -M . -m nomod t.sv -I inc
expect "--vpi-module missing" 1 'cannot find VPI module nomod' $TALOS run --vpi-dir=. --vpi-module=nomod t.sv -I inc

# -------------------------------------------------- errors, exit codes
expect "unknown option" 2 "unknown option '--foo' \(did you mean '--fst'\?\)" $TALOS run --foo t.sv
expect "unknown option: typo" 2 "did you mean '--jit'" $TALOS run --jti t.sv
expect "unknown option: =VALUE" 2 "unknown option '--frobnicate'$" $TALOS run --frobnicate=3 t.sv
expect "unknown single-dash option" 2 "unknown option '-Q'" $TALOS run -Q t.sv
expect "unknown option: hint" 2 "Try 'talos run --help'" $TALOS run --foo t.sv
expect "missing value" 2 "option '--max-time' needs a value" $TALOS run t.sv --max-time
expect "missing value (short)" 2 "option '-I' needs a value" $TALOS run t.sv -I
expect "bad number" 2 "invalid value 'abc' for '--seed'" $TALOS run --seed abc t.sv
expect "bad timescale" 2 "invalid timescale" $TALOS run --timescale 1ns t.sv
expect "flag with value" 2 "option '--jit' takes no value" $TALOS run --jit=1 t.sv
expect "-P without =" 2 "needs NAME=VALUE" $TALOS run -P foo t.sv
expect "no input files" 2 'no input files' $TALOS run --jit
expect "no input files: hint" 2 'usage: talos run \[OPTIONS\] FILES' $TALOS run
expect "missing command file" 2 'nofile.f' $TALOS run -f nofile.f
expect "missing source file" 1 '' $TALOS run nofile.sv
expect "\$fatal exits 1" 1 'FATAL: .*stop here' $TALOS run fatal.sv
printf 'module t; initial begin $error("bad"); $display("goes on"); end endmodule\n' > err_exit.sv
printf 'module t; logic c = 0; assert property (@(posedge c) 0); initial #1 c = 1; endmodule\n' > sva.sv
printf 'module t; initial assert (0) else $info("known"); endmodule\n' > info.sv
for m in --jit --no-jit; do
  expect "\$error exits 0 $m" 0 'goes on' $TALOS run $m err_exit.sv
  expect "--error-exit: \$error $m" 1 'goes on' $TALOS run $m --error-exit err_exit.sv
  expect "--error-exit: assertion $m" 1 'Assertion failed' $TALOS run $m --error-exit sva.sv
  expect "--error-exit: \$info $m" 0 'known' $TALOS run $m --error-exit info.sv
done
if grep -q after out.txt; then bad "\$fatal did not stop"; else ok; fi
expect "\$fatal exits 1 (--no-jit)" 1 'stop here' $TALOS run --no-jit fatal.sv
expect "\$error exits 0" 0 'ERROR: .*reported' $TALOS run err.sv
expect "cov: no subcommand" 2 'missing subcommand' $TALOS cov
expect "cov: typo" 2 "did you mean 'merge'" $TALOS cov mrege a.db
expect "cov merge: no databases" 2 'no coverage databases' $TALOS cov merge
expect "cov report: missing database" 1 '' $TALOS cov report nofile.db
expect "cov: unknown option" 2 "unknown option '--frob'" $TALOS cov merge --frob a.db

# ------------------------------------------------- more run options
mkdir -p lib2
printf 'module leaf; initial $display("leaf from .vl"); endmodule\n' > lib2/leaf.vl
printf 'module top; leaf u(); endmodule\n' > libtop.sv
expect "--lib-ext" 0 'leaf from .vl' $TALOS run -y lib2 --lib-ext .vl libtop.sv
same "+libext+ = --lib-ext" $TALOS run -y lib2 +libext+.vl libtop.sv -- $TALOS run -y lib2 --lib-ext .vl libtop.sv
expect "-y without the extension" 1 'unknown module leaf' $TALOS run -y lib2 libtop.sv
printf -- '-I ${INCDIR}\n' > envb.f
printf -- '-I $(INCDIR)\n' > envp.f
INCDIR=inc INCDIR=inc alias_ok "-f FILE with \$(VAR)" -f envp.f -D FOO=3 -P P=4 t.sv
printf -- '-f loop.f\n' > loop.f
expect "-f loop" 2 'command files nested too deeply' $TALOS run -f loop.f t.sv
printf 'module s; logic clk = 0, x = 1; always #1 clk = ~clk;\n  ap: assert property (@(posedge clk) x); cp: cover property (@(posedge clk) x);\n  initial #4 $finish; endmodule\n' > stats.sv
expect "--stats" 0 '^time=4 wall=' $TALOS run --stats stats.sv
expect "--stats: assertion summary" 0 'attempts 2, passed 2 \(\+0 vacuous\), failed 0' $TALOS run --stats stats.sv
expect "--stats: cover summary" 0 'cover s.cp: 2 hits in 2 attempts' $TALOS run --no-jit --stats stats.sv
printf 'covergroup cg with function sample(int v); coverpoint v { bins lo = {[0:3]}; bins hi = {[4:7]}; } endgroup\nmodule c; cg g = new; initial begin g.sample(1); g.sample(2); end endmodule\n' > cg.sv
expect "--coverage-report FILE" 0 '' $TALOS run --coverage-report rep.txt cg.sv
if grep -q 'uncovered bins: hi' rep.txt && ! grep -q 'coverage report' out.txt; then ok; else bad "--coverage-report: file content"; fi
$TALOS run --coverage cg.sv > cov.txt 2>&1
if diff -q rep.txt cov.txt > /dev/null; then ok; else bad "--coverage-report = --coverage"; fi
expect "--coverage-report: unwritable" 1 'cannot write nodir/rep.txt' $TALOS run --coverage-report nodir/rep.txt cg.sv
expect "--coverage-db: unwritable" 1 'error: coverage database: ' $TALOS run --coverage-db nodir/cov.db cg.sv
printf 'module cc; logic [1:0] s = 0; logic t = 0;\n  initial begin if (t) s = 1; #1 s = 2; #1 s = 0; end\nendmodule\n' > cc.sv
expect "--code-coverage: statements" 0 'statements: 75.00% \(3/4\)' $TALOS run --code-coverage --coverage cc.sv
if grep -q 'not executed: cc.sv:2' out.txt && grep -q 'not toggled: cc.s (0->1 1/2, 1->0 1/2)' out.txt && grep -q 'not toggled: cc.t (0->1 0/1' out.txt; then ok; else bad "--code-coverage: report"; fi
expect "--code-coverage: --jit" 0 'total: statements 75.00% \(3/4\), toggle 33.33% \(2/6\)' $TALOS run --jit --code-coverage --coverage cc.sv
expect "no --code-coverage: no code coverage report" 0 '' $TALOS run --coverage cc.sv
if grep -q 'code coverage' out.txt; then bad "--coverage without --code-coverage"; else ok; fi
expect "help: suggestion" 2 "no help on 'rnu' \(did you mean 'run'\?\)" $TALOS help rnu
expect "help: unknown" 2 "no help on 'frob' \(commands: " $TALOS help frob
printf 'module p; wire \\a+b = 1; initial $display("t\\t\\\\ \\001 %%0d", \\a+b ); endmodule\n' > esc.sv
$TALOS preprocess esc.sv -o esc_pp.sv > /dev/null 2>&1
same "preprocess: escaped names and string escapes" $TALOS run esc.sv -- $TALOS run esc_pp.sv

# ------------------------------------------------- $dumpports (EVCD, IEEE 1800-2017 21.7)
cat > dp.sv <<'SV'
module dut(input clk, input [3:0] d, output reg [3:0] q, inout io);
  always @(posedge clk) q <= d;
  assign io = q[0] ? 1'bz : 1'b0;
endmodule
module top;
  reg clk = 0; reg [3:0] d = 4'b10x1;
  wire [3:0] q; wire io;
  dut u(.clk(clk), .d(d), .q(q), .io(io));
  always #5 clk = ~clk;
  initial begin
    $dumpports(u, "dp.evcd");
    #12 d = 4'h3;
    #10 $dumpportsoff("dp.evcd");
    #10 $dumpportson("dp.evcd");
    #3 $dumpportsall;
    #10 $finish;
  end
endmodule
SV
cat > dp.ref <<'EVCD'
$timescale
	1s
$end
$scope module top.u $end
$var port 1 <0 clk $end
$var port [3:0] <1 d $end
$var port [3:0] <2 q $end
$var port 1 <3 io $end
$upscope $end
$enddefinitions $end
#0
$dumpports
pD 6 0 <0
pUDNU 6 6 <1
pXXXX 6 6 <2
p? 6 6 <3
$end
#5
pU 0 6 <0
pHLXH 6 6 <2
pF 0 0 <3
#10
pD 6 0 <0
#12
pDDUU 6 6 <1
#15
pU 0 6 <0
pLLHH 6 6 <2
#20
pD 6 0 <0
#22
$dumpportsoff
pN 6 6 <0
pNNNN 6 6 <1
pXXXX 6 6 <2
p? 6 6 <3
$end
#32
$dumpportson
pD 6 0 <0
pDDUU 6 6 <1
pLLHH 6 6 <2
pF 0 0 <3
$end
#35
$dumpportsall
pU 0 6 <0
pDDUU 6 6 <1
pLLHH 6 6 <2
pF 0 0 <3
$end
#40
pD 6 0 <0
$vcdclose #45 $end
EVCD
for m in --jit --no-jit; do
  rm -f dp.evcd
  $TALOS run $m dp.sv > /dev/null 2>&1
  # the $date and $version sections vary
  if [ -f dp.evcd ] && sed '1,/^\$version/d' dp.evcd | sed '1,/^\$end/d' | diff -q dp.ref - > /dev/null; then ok; else bad "\$dumpports $m"; fi
done

# ------------------------------------------------- preprocessor errors
pp() { # NAME LINE MESSAGE SOURCE: talos check fails with FILE:LINE: MESSAGE
  printf '%s\n' "$4" > pp.sv
  expect "preprocessor: $1" 1 "^pp.sv:$2: $3" $TALOS check pp.sv
}
pp "unterminated \`ifdef" 3 'unterminated `ifdef' '`ifdef A
module m; endmodule'
pp "\`else without \`ifdef" 2 '`else without `ifdef' 'module m; endmodule
`else'
pp "\`elsif without \`ifdef" 2 '`elsif without `ifdef' 'module m; endmodule
`elsif B'
pp "\`endif without \`ifdef" 2 '`endif without `ifdef' 'module m; endmodule
`endif'
pp "line count after a skipped string" 5 '`endif without `ifdef' '`ifdef A
"skipped
`endif
module m; endmodule
`endif'
pp "bad \`ifdef expression" 3 "expected an operator or ')'" 'module m; endmodule
`ifdef (A &&
 B C)
`endif'
pp "\`ifdef without a name" 1 '`ifdef needs a macro name' '`ifdef
module m; endmodule
`endif'
pp "line count after a multi-line \`ifdef expression" 4 '`endif without `ifdef' '`ifdef (A ||
  B) `endif
module m; endmodule
`endif'
pp "undefined macro" 1 'undefined macro `NOPE' 'module m; initial $display(`NOPE); endmodule'
pp "macro needs arguments" 2 'macro `F needs arguments' '`define F(a) a
module m; initial $display(`F); endmodule'
pp "too many macro arguments" 2 'too many arguments to macro `F' '`define F(a) a
module m; initial $display(`F(1,2)); endmodule'
pp "missing macro argument" 2 'missing argument b of macro `F' '`define F(a,b) a+b
module m; initial $display(`F(1)); endmodule'
pp "bad macro parameters" 2 'bad macro parameters' 'module m; endmodule
`define F(a b'
pp "directive as macro name" 1 '`ifdef is a compiler directive' '`define ifdef 1
module m; endmodule'
pp "bad \`include" 1 'bad `include' '`include foo
module m; endmodule'
pp "missing include file" 1 'cannot find include file nofile.svh' '`include "nofile.svh"
module m; endmodule'
pp "unterminated comment" 3 'unterminated comment' 'module m; /* never closed
endmodule'
pp "unterminated attribute" 1 'unterminated attribute instance' '(* a = 1
module m; endmodule'
pp "\`end_keywords alone" 1 '`end_keywords without `begin_keywords' '`end_keywords
module m; endmodule'
pp "bad \`timescale" 1 'bad `timescale 3ns/1ps' '`timescale 3ns/1ps
module m; endmodule'
pp "newline in a string" 1 'unterminated string literal \(a newline' 'module m; initial $display("abc
"); endmodule'
printf 'module m; initial $display("abc' > ppeof.sv
expect "preprocessor: string at end of file" 1 '^ppeof.sv:1: unterminated string literal$' $TALOS check ppeof.sv
printf 'module m; initial $display("a\\\nb"); endmodule\n' > ppnl.sv
expect "escaped newline in a string" 0 '^ab$' $TALOS run ppnl.sv

# use before declaration: an error unless the order is relaxed
printf 'module m;\n  initial begin v = 1; $display("v=%%0d", v); end\n  integer v;\nendmodule\n' > order.sv
expect "use before declaration" 1 'v is used before its declaration' $TALOS run order.sv
expect "--relaxed-declaration-order" 0 '^v=1$' $TALOS run --relaxed-declaration-order order.sv
expect "-gno-strict-declaration" 0 '^v=1$' $TALOS run -gno-strict-declaration order.sv
expect "-gno-strict-net-var-declaration" 0 '^ok:' $TALOS check -gno-strict-net-var-declaration order.sv
# an ANSI port whose type names a localparam of the module body
printf 'module m #(parameter A = 6) (input wire [W-1:0] a, output wire [W-1:0] y);\n  localparam W = A - 2;\n  assign y = a;\nendmodule\nmodule t;\n  wire [3:0] y;\n  m u(.a(4%sd9), .y(y));\n  initial #1 $display("y=%%0d w=%%0d", y, $bits(u.a));\nendmodule\n' "'" > portorder.v
expect "port type before a localparam" 1 'portorder.v:1: W is used before its declaration' $TALOS run portorder.v
expect "port type before a localparam, relaxed" 0 '^y=9 w=4$' $TALOS run --relaxed-declaration-order portorder.v
expect "port type before a localparam, relaxed, --no-jit" 0 '^y=9 w=4$' $TALOS run --no-jit -gno-strict-declaration portorder.v

# language versions (22.14): SystemVerilog syntax under a 1364 keyword set
printf 'module m;\n  integer x;\n  initial begin\n    x = 1;\n    x++;\n    $display("x=%%0d", x);\n  end\nendmodule\n' > std.v
expect "--std 1364-2005 rejects ++" 1 '^std.v:5: syntax error: `\+\+` is SystemVerilog syntax' $TALOS run --std 1364-2005 std.v
expect "-g2005 rejects ++" 1 'is SystemVerilog syntax' $TALOS run -g2005 std.v
expect "--std-v 1364-2001 rejects ++" 1 'is SystemVerilog syntax' $TALOS run --std-v 1364-2001 std.v
expect "default accepts ++" 0 '^x=2$' $TALOS run std.v
printf 'module m;\n  reg [7:0] chandle;\n  initial begin\n    chandle = 5;\n    $display("%%0d", chandle);\n  end\nendmodule\n' > stdch.v
expect "--std 1364-2005: chandle is an identifier" 0 '^5$' $TALOS run --std 1364-2005 stdch.v
expect "chandle is a keyword of 1800" 1 'syntax error' $TALOS run stdch.v
printf 'module m;\n  initial begin\n    begin\n      integer y;\n    end\n  end\nendmodule\n' > stdblk.v
expect "--std 1364-2005: declaration in an unnamed block" 1 '^stdblk.v:4: syntax error: a declaration in an unnamed block' $TALOS run --std 1364-2005 stdblk.v
printf 'module m;\n  initial begin : b\n  end : b\nendmodule : m\n' > stdlab.v
expect "--std 1364-2005: end label" 1 '^stdlab.v:3: syntax error: a label after an end keyword' $TALOS run --std 1364-2005 stdlab.v
printf 'module m;\n  reg [7:0] mem [4];\nendmodule\n' > stddim.v
expect "--std 1364-2005: unpacked dimension size" 1 '^stddim.v:2: syntax error: an unpacked dimension given by its size' $TALOS run --std 1364-2005 stddim.v

# --wave: the same dump as $dumpvars gives, without it in the design
sed 's/^module top/module wtop/; s/\$dumpvars;//' "$ROOT/tests/fst/basic.sv" > wave.sv
sed 's/^module top/module wtop/' "$ROOT/tests/fst/basic.sv" > wavedv.sv
$TALOS run wavedv.sv > /dev/null 2>&1 && mv dump.vcd wave_ref.vcd
same "--wave = \$dumpvars" sh -c "$TALOS run --wave w1.vcd wave.sv && cat w1.vcd" -- cat wave_ref.vcd
same "--wave = \$dumpvars, --no-jit" sh -c "$TALOS run --no-jit --wave w1.vcd wave.sv && cat w1.vcd" -- cat wave_ref.vcd
expect "--wave ignores \$dumpvars" 0 'note: --wave: \$dumpvars and the other' $TALOS run --wave w2.vcd wavedv.sv
same "--wave with \$dumpvars" cat w2.vcd -- cat wave_ref.vcd
same "--wave-scope" sh -c "$TALOS run --wave w3.vcd --wave-scope wtop.s wave.sv && grep -c '[\$]var' w3.vcd" -- echo 3
same "--wave-scope: a variable and a port" sh -c "$TALOS run --wave w3.vcd --wave-scope wtop.w --wave-scope wtop.s.a wave.sv && grep -c '[\$]var' w3.vcd" -- echo 2
same "--wave-depth" sh -c "$TALOS run --wave w3.vcd --wave-depth 1 wave.sv && grep -c '[\$]scope' w3.vcd" -- echo 1
expect "--wave-scope: unknown" 1 '^error: --wave-scope: no scope or variable wtop.t \(did you mean wtop' $TALOS run --wave w4.vcd --wave-scope wtop.t wave.sv
expect "--wave: unwritable file" 1 '^error: --wave: nodir/w.vcd: ' $TALOS run --wave nodir/w.vcd wave.sv
expect "--wave-depth without --wave" 2 'need --wave FILE' $TALOS run --wave-depth 1 wave.sv
printf 'module m;\n  reg [7:0] a = 0; int q[$];\n  initial begin #5 a = 7; while (a) ; end\nendmodule\n' > waveerr.sv
expect "--wave: run-time error" 1 'endless loop' $TALOS run --wave w5.vcd waveerr.sv
same "--wave: the last changes before a run-time error" sed -n '/^#5/,$p' w5.vcd -- printf '#5\nb111 !\n'

# every error of a stage is reported, without those that follow from another
for f in "$ROOT"/tests/errors/*.sv; do
  n=$(basename "$f" .sv); cp "$f" .
  same "errors: $n" $TALOS check "$n.sv" -- sh -c "cat '${f%.sv}.expect'; exit 1"
done
same "--max-errors 1" $TALOS check --max-errors 1 syntax.sv -- sh -c "head -1 '$ROOT/tests/errors/syntax.expect'; exit 1"
expect "--max-errors 3" 1 '^too many errors: only the first 3 are shown' $TALOS check --max-errors 3 syntax.sv
same "run reports them too" $TALOS run elab.sv -- $TALOS check elab.sv

# --lint: every rule (tests/lint/rules.sv has the cases that are fine too)
cp "$ROOT"/tests/lint/{rules,calls}.sv .
same "--lint" $TALOS check --lint rules.sv -- cat "$ROOT/tests/lint/rules.expect"
same "--lint: calls, shifts, x and z" $TALOS check --lint calls.sv -- cat "$ROOT/tests/lint/calls.expect"
expect "--no-lint" 0 '^12 warnings$' $TALOS check --no-lint latch rules.sv
expect "--no-lint: an unknown rule" 1 'unknown rule latsh \(did you mean latch' $TALOS check --no-lint latsh rules.sv
expect "--lint-error" 1 '^14 warnings$' $TALOS check --lint-error rules.sv
same "run ignores --lint" $TALOS run --lint-error std.v -- $TALOS run std.v
expect "--lint-error without warnings" 0 '^ok' $TALOS check --lint-error std.v
same "no --lint, no warnings" sh -c "$TALOS check rules.sv 2>&1 | grep -c warning" -- sh -c 'echo 0; exit 1'

# --libmap and configurations (IEEE 1800-2017 clause 33)
mkdir -p maps/rtl maps/gate/sub maps/tb
cat > maps/tb/top.v <<'E'
module top;
  reg [7:0] a = 3, b = 4; wire [7:0] s1, s2, s3;
  adder #(8) a1(a, b, s1);
  mid m(a, b, s2);
  adder #(8, 5) arr[1:0](a, b, s3);
endmodule
module mid(input [7:0] a, b, output [7:0] s);
  adder #(.W(8)) a2(a, b, s);
endmodule
E
cat > maps/rtl/adder.v <<'E'
module adder #(parameter W = 4, D = 1) (input [W-1:0] a, b, output [W-1:0] s);
  initial $display("%m %l W=%0d D=%0d", W, D);
  leaf l();
endmodule
`include "leaf.vh"
E
echo 'module leaf; initial $display("%m %l"); endmodule' > maps/rtl/leaf.vh
{ grep -v include maps/rtl/adder.v; cat maps/rtl/leaf.vh; grep -v 'include\|leaf' maps/rtl/adder.v | sed 's/adder/fast/'; } > maps/gate/sub/adder.v
cat > maps/lib.map <<'E'
/* the libraries */ library rtlLib rtl/*.v; // rtl
library gateLib .../sub/;
library tbLib "tb/top.v", tb/*.v;
E
cat > maps/cfg.v <<'E'
config c_gate; design tbLib.top; default liblist gateLib tbLib; endconfig : c_gate
config c_mix;
  localparam D = 7;
  design tbLib.top;
  default liblist rtlLib tbLib;
  instance top.m liblist gateLib tbLib;
  instance top.arr[0] use gateLib.adder;
  instance top.a1 use #(.D(D + 1));
endconfig
config c_cell;
  design tbLib.top;
  default liblist rtlLib tbLib;
  cell adder use gateLib.fast #(.D());
  cell rtlLib.leaf use gateLib.leaf;
  instance top.a1 use rtlLib.adder #();
endconfig
config sub; design gateLib.adder; default liblist gateLib; instance adder.l use rtlLib.leaf; endconfig
config c_hier; design tbLib.top; default liblist rtlLib tbLib; instance top.m.a2 use sub:config; endconfig
E
MAPF="maps/tb/top.v maps/rtl/adder.v maps/gate/sub/adder.v"
# libs NAME TOP LINES: the bindings, `instance library.cell parameters`
libs() {
  $TALOS run --libmap maps/lib.map --top $2 maps/cfg.v $MAPF 2>&1 | sort > a.txt
  printf "$3" | sort > b.txt
  if diff a.txt b.txt > diff.txt; then ok; else bad "$1"; head -8 diff.txt; fi
}
libs "libraries without a configuration" top 'top.a1 rtlLib.adder W=8 D=1\ntop.a1.l rtlLib.leaf\ntop.m.a2 rtlLib.adder W=8 D=1\ntop.m.a2.l rtlLib.leaf\ntop.arr[0] rtlLib.adder W=8 D=5\ntop.arr[0].l rtlLib.leaf\ntop.arr[1] rtlLib.adder W=8 D=5\ntop.arr[1].l rtlLib.leaf\n'
libs "config: default liblist" c_gate 'top.a1 gateLib.adder W=8 D=1\ntop.a1.l gateLib.leaf\ntop.m.a2 gateLib.adder W=8 D=1\ntop.m.a2.l gateLib.leaf\ntop.arr[0] gateLib.adder W=8 D=5\ntop.arr[0].l gateLib.leaf\ntop.arr[1] gateLib.adder W=8 D=5\ntop.arr[1].l gateLib.leaf\n'
libs "config: instance clauses" c_mix 'top.a1 rtlLib.adder W=8 D=8\ntop.a1.l rtlLib.leaf\ntop.m.a2 gateLib.adder W=8 D=1\ntop.m.a2.l gateLib.leaf\ntop.arr[0] gateLib.adder W=8 D=5\ntop.arr[0].l rtlLib.leaf\ntop.arr[1] rtlLib.adder W=8 D=5\ntop.arr[1].l rtlLib.leaf\n'
libs "config: cell clauses" c_cell 'top.a1 rtlLib.adder W=4 D=1\ntop.a1.l gateLib.leaf\ntop.m.a2 gateLib.fast W=8 D=1\ntop.arr[0] gateLib.fast W=8 D=1\ntop.arr[1] gateLib.fast W=8 D=1\n'
libs "config: hierarchical" c_hier 'top.a1 rtlLib.adder W=8 D=1\ntop.a1.l rtlLib.leaf\ntop.m.a2 gateLib.adder W=8 D=1\ntop.m.a2.l rtlLib.leaf\ntop.arr[0] rtlLib.adder W=8 D=5\ntop.arr[0].l rtlLib.leaf\ntop.arr[1] rtlLib.adder W=8 D=5\ntop.arr[1].l rtlLib.leaf\n'
printf 'include "maps/lib.map";\nconfig mc; design tbLib.top;\n default liblist gateLib tbLib; endconfig : mc\n' > m2.map
expect "--libmap: include and a configuration" 0 '^top.a1 gateLib.adder' $TALOS run --libmap m2.map --top mc $MAPF
expect "--libmap with -y" 0 '^top.a1 gateLib.adder' $TALOS run --libmap maps/lib.map -y maps/gate/sub --top c_gate maps/cfg.v maps/tb/top.v
printf 'library a maps/rtl/*.v; library b maps/rtl/add*.v;\n' > m3.map
expect "--libmap: a file in two libraries" 1 'in the libraries a and b' $TALOS run --libmap m3.map $MAPF
printf 'library a maps/rtl/*.v\nlibrary b x;' > m4.map
expect "--libmap: a syntax error" 1 "m4.map:2: expected ',' or ';'" $TALOS run --libmap m4.map $MAPF
expect "--libmap: no such file" 1 'nofile.map: ' $TALOS run --libmap nofile.map $MAPF
# cfgerr NAME PATTERN CLAUSES
cfgerr() {
  printf 'config c; %s endconfig\n' "$3" > cfgerr.v
  expect "config: $1" 1 "$2" $TALOS run --libmap maps/lib.map --top c cfgerr.v $MAPF
}
cfgerr "cell not in the liblist" 'unknown module adder \(config c searches the libraries tbLib\)' 'design tbLib.top; default liblist tbLib;'
cfgerr "design cell" 'config c: no cell top in library work' 'design top;'
cfgerr "unknown library" 'config c: unknown library nolib' 'design tbLib.top; default liblist nolib;'
cfgerr "path" 'config c: instance tap.a1 is not below a cell' 'design tbLib.top; instance tap.a1 liblist gateLib;'
cfgerr "unknown cell" 'config c: no cell nocell in library gateLib' 'design tbLib.top; default liblist rtlLib tbLib; instance top.a1 use gateLib.nocell;'
cfgerr "unknown parameter" 'unknown parameter QQ' 'design tbLib.top; default liblist rtlLib tbLib; instance top.a1 use #(.QQ(1));'
cfgerr "unknown config" 'config c: unknown config foo' 'design tbLib.top; default liblist rtlLib tbLib; instance top.a1 use foo:config;'
cfgerr "two defaults" 'more than one default clause' 'design tbLib.top; default liblist rtlLib; default liblist gateLib;'
cfgerr "two clauses" 'more than one clause for instance top.a1' 'design tbLib.top; instance top.a1 liblist gateLib; instance top.a1 use gateLib.fast;'
cfgerr "liblist of a library cell" 'which names its library' 'design tbLib.top; cell rtlLib.adder liblist gateLib;'
cfgerr "no design" 'config c has no design statement' 'default liblist rtlLib;'
printf 'config c; design tbLib.top; default liblist rtlLib tbLib; instance top.zz liblist gateLib; endconfig\n' > cfgerr.v
expect "config: an instance that does not exist" 0 'instance top.zz is not an instance' $TALOS run --libmap maps/lib.map --top c cfgerr.v $MAPF

# --uvm-dpi: UVM's dpi/uvm_dpi.cc must be found; the C++ compiler must run
printf 'module m;\n  initial $display("ok");\nendmodule\n' > uvmd.sv
expect "--uvm-dpi without UVM" 1 '^error: --uvm-dpi: cannot find UVM' env -u UVM_HOME $TALOS run --uvm-dpi uvmd.sv
mkdir -p uvmfake/src/dpi && : > uvmfake/src/dpi/uvm_dpi.cc
expect "--uvm-dpi without a C++ compiler" 1 "^error: --uvm-dpi: cannot run the C\\+\\+ compiler 'talos-no-cxx'" env UVM_HOME="$OUT/uvmfake" CXX=talos-no-cxx TALOS_CACHE_DIR="$OUT/cache" $TALOS run --uvm-dpi uvmd.sv

echo "CLI: $pass passed, $fail failed"
for n in "${failed[@]}"; do echo "--- $n"; done
[ $fail = 0 ]
