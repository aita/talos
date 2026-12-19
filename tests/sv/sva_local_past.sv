// Sampled value functions of local variables (IEEE 1800-2017 16.10, 16.9.3):
// the value of a local variable at the previous clock tick is the one the
// thread had at the end of that tick; each thread (each attempt, each
// branch of an `or`) has its own history. Before the thread's first tick
// the history holds the expression at time 0 with the local variables at
// their default values.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): i == k
  wire en = i[0];

  property p_past;
    int x;
    @(posedge clk) (i == 1, x = i) ##1 (1, x += 10) ##1 (1, x += 100, $display("%0t past: x=%0d past=%0d past2=%0d", $time, x, $past(x), $past(x, 2)));
  endproperty
  c_past: cover property (p_past);

  // before the first tick: the default value of the type
  property p_first;
    logic [3:0] y;
    int n;
    @(posedge clk) (i == 1, y = 4'd5, n = 7) ##0 (1, $display("%0t first: past(y)=%b past(n)=%0d sampled(n)=%0d", $time, $past(y), $past(n), $sampled(n)));
  endproperty
  c_first: cover property (p_first);

  // the branches of an or have their own histories
  property p_fork;
    int x;
    @(posedge clk) (i == 1, x = i) ##1 ((1, x = 5) or (1, x = 6)) ##1 (1, $display("%0t fork: x=%0d past=%0d", $time, x, $past(x)));
  endproperty
  c_fork: cover property (p_fork);

  // so do overlapping attempts
  property p_attempts;
    int x;
    @(posedge clk) (i inside {1, 2}, x = i) ##1 (1, x = x * 10) ##1 (1, $display("%0t attempts: x=%0d past2=%0d", $time, x, $past(x, 2)));
  endproperty
  c_attempts: cover property (p_attempts);

  property p_edges;
    logic b;
    @(posedge clk) (i == 1, b = 0) ##1 (1, b = 1) ##0 $rose(b) ##1 $stable(b) ##1 (1, b = 0) ##0 $fell(b) ##0 ($changed(b), $display("%0t edges: rose, stable, fell, changed", $time));
  endproperty
  c_edges: cover property (p_edges);

  // gating: the history only moves at ticks where en holds
  property p_gate;
    int x;
    @(posedge clk) (i == 1, x = 1) ##1 (1, x = 2) ##1 (1, $display("%0t gate: past=%0d gated=%0d", $time, $past(x), $past(x, 1, en)));
  endproperty
  c_gate: cover property (p_gate);

  // an expression of local variables and signals, in a boolean
  property p_expr;
    int x;
    @(posedge clk) (i == 1, x = 100) |=> ($past(x + i) == 101 && $past(x * 2, 1) == 200, $display("%0t expr: past(x+i)=%0d", $time, $past(x + i)));
  endproperty
  a_expr: assert property (p_expr) else $display("%0t a_expr fail", $time);

  // in the consequent of an implication, and in a sequence with a local
  // formal argument
  sequence s_acc(local input int acc);
    (1, acc += i) ##1 (1, acc += i) ##0 (acc > $past(acc), $display("%0t s_acc: acc=%0d past=%0d", $time, acc, $past(acc)));
  endsequence
  property p_imp;
    int x;
    @(posedge clk) (i == 3, x = i) |=> (x == $past(x), $display("%0t imp: x=%0d", $time, x)) ##0 s_acc(x);
  endproperty
  a_imp: assert property (p_imp) else $display("%0t a_imp fail", $time);

  property p_rep;
    int x;
    @(posedge clk) (i == 1, x = 0) ##1 ((1, x += i) ##0 (1, $display("%0t rep: x=%0d past=%0d", $time, x, $past(x))))[*3];
  endproperty
  c_rep: cover property (p_rep);

  // after an and, the history of a variable comes from the operand its
  // value comes from
  property p_and;
    int x, y;
    @(posedge clk) (i == 1, x = 1, y = 1) ##1 (((1, x = 50) ##2 1) and ((1, y = 60) ##1 (1, y = 61)))
      ##0 (1, $display("%0t and: x=%0d y=%0d px=%0d py=%0d", $time, x, y, $past(x), $past(y)));
  endproperty
  c_and: cover property (p_and);

  initial begin
    $assertvacuousoff;
    #100 $finish;
  end
endmodule
