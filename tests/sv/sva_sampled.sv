// Sampled-value functions: $rose, $fell, $stable, $changed, $past (with a
// number of ticks and a gating expression) and $sampled, in clocked always
// blocks and in assertions. Assertions and these functions see the values
// sampled at the beginning of the time slot (Preponed region), so updates
// made at the clock edge itself -- by non-blocking or blocking assignments,
// in whatever order the processes run -- are seen one tick later.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] q = 0;
  logic en = 0, x = 0, y = 0;
  always @(posedge clk) q <= q + 1;
  always @(posedge clk) en <= q[0];
  // a blocking update at the clock edge, racing with the readers below
  always @(posedge clk) y = q[1];
  initial begin
    #15 x = 1;
    #20 x = 0;
  end
  initial #70 $finish;
  // no clock to infer here: the clocking event is an argument
  initial begin
    repeat (3) @(posedge clk);
    $display("%0t explicit clock: past=%0d rose=%b", $time, $past(q, 1, , @(posedge clk)), $rose(q[0], @(posedge clk)));
  end

  always @(posedge clk)
    $display("%0t q=%0d past=%0d past2=%0d gated=%0d rose=%b fell=%b stable=%b changed=%b",
             $time, q, $past(q), $past(q, 2), $past(q, 1, en), $rose(q[0]), $fell(q[0]), $stable(q[3:2]), $changed(q[1]));
  always @(posedge clk) $display("%0t sampled x=%b y=%b", $time, $sampled(x), $sampled(y));

  // x rises at 15 (same slot as the clock edge): sampled from 25 on
  a_x: assert property (@(posedge clk) x == 0) else $display("%0t a_x failed (x sampled as 1)", $time);
  // y is assigned with = at the edge from q (updated with <=): sampled y is
  // q[1] of the previous tick
  a_y: assert property (@(posedge clk) y == $past(q[1])) else $display("%0t a_y failed", $time);
  a_q: assert property (@(posedge clk) ##1 q == $past(q) + 4'd1) else $display("%0t a_q failed", $time);
  a_rose: assert property (@(posedge clk) $rose(q[0]) |-> !$past(q[0]) && $stable(q[3])) else $display("%0t a_rose failed", $time);
endmodule
