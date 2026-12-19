// Local variable formal arguments of sequences and properties (IEEE
// 1800-2017 16.8.2, 16.10): local input formals are initialized with the
// actual argument when the instance starts and can be assigned; local
// output / inout formals pass the value back to a local variable of the
// instantiating sequence at the match.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): bit k
  logic [0:15] GO = 16'b0100_0010_0000_0000;
  logic [0:15] B  = 16'b0110_0011_1000_0000;
  wire go = GO[i], b = B[i];
  int d;
  assign d = i * 10;

  // accumulate d while en holds for two ticks, starting from acc
  sequence s_sum(logic en, local input int acc, local output int res);
    (en, acc += d)[*2] ##0 (1, res = acc);
  endsequence

  property p_out;
    int total;
    @(posedge clk) go |-> s_sum(b, 1000, total) ##1 (1, $display("%0t out total=%0d", $time, total));
  endproperty
  a_out: assert property (p_out) $display("%0t a_out pass", $time);
    else $display("%0t a_out fail", $time);

  sequence s_twice(local inout int v);
    (1, v = v * 2) ##1 (1, v += 1);
  endsequence

  property p_inout;
    int z;
    @(posedge clk) (go, z = d) |-> s_twice(z) ##0 (1, $display("%0t inout z=%0d", $time, z));
  endproperty
  a_inout: assert property (p_inout) $display("%0t a_inout pass", $time);

  // a property with a local input formal, assigned in the antecedent
  property p_lim(local input int lim, logic en);
    (en, lim += d) |=> d > lim - 15;
  endproperty
  a_lim: assert property (@(posedge clk) p_lim(5, go)) $display("%0t a_lim pass", $time);
    else $display("%0t a_lim fail", $time);

  // a local input formal without an actual uses its default
  sequence s_def(local input int base = 7);
    (1, base += d) ##1 (1, $display("%0t def base=%0d", $time, base));
  endsequence
  c_def: cover property (@(posedge clk) go ##0 s_def());

  // q has no type of its own: it is a local input int like p
  sequence s_pair(local input int p, q);
    (1, q++, p += q) ##1 (1, $display("%0t pair p=%0d q=%0d", $time, p, q));
  endsequence
  c_pair: cover property (@(posedge clk) go ##0 s_pair(d, 3));

  initial begin
    $assertvacuousoff;
    #120 $finish;
  end
endmodule
