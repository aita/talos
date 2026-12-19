// Concurrent assertions in procedural code (IEEE 1800-2017 16.14.6):
// the clock is inferred from the always block and an attempt starts only
// at clock ticks where the statement was executed.
module top;
  logic clk = 0, en = 0, a = 0, b = 0;
  always #5 clk = ~clk;

  always @(posedge clk) begin
    if (en) begin
      chk: assert property (a |=> b) else $display("%0t fail chk", $time);
    end
    c2: cover property (a ##1 b) $display("%0t cover c2", $time);
    if (!en)
      assert property ($rose(b) |-> a) $display("%0t pass rose", $time);
      else $display("%0t fail rose", $time);
  end

  // explicit clock overrides the inferred one
  always @(negedge clk)
    neg: assert property (@(posedge clk) a |-> ##1 a)
      else $display("%0t fail neg", $time);

  initial begin
    @(negedge clk) a = 1; en = 1;          // t=10: chk starts at 15
    @(negedge clk) a = 1; b = 0;           // t=20: chk fails at 25
    @(negedge clk) en = 0; a = 1; b = 1;   // t=30: chk not started at 35
    @(negedge clk) a = 0; b = 0;           // t=40
    @(negedge clk) b = 1;                  // t=50: rose(b) without a at 55
    @(negedge clk) $finish;
  end
endmodule
