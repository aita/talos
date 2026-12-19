// rejected: $past with a number of ticks below 1 (16.9.3)
module top;
  logic clk = 0, a = 0;
  always #1 clk = ~clk;
  assert property (@(posedge clk) a |-> $past(a, 0));
  initial #10 $finish;
endmodule
