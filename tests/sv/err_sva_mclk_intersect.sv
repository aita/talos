// rejected: the operands of intersect are differently clocked (IEEE
// 1800-2017 16.13.1)
module top;
  logic clk1 = 0, clk2 = 0, a, b, c;
  assert property (@(posedge clk1) (a ##1 b) intersect (@(posedge clk2) b ##1 c));
endmodule
