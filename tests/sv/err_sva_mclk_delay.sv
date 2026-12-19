// rejected: differently clocked sequences can only be joined by ##1 or ##0
// (IEEE 1800-2017 16.13.1)
module top;
  logic clk1 = 0, clk2 = 0, a, b;
  assert property (@(posedge clk1) a ##2 @(posedge clk2) b);
endmodule
