// rejected: x is assigned in the first operand of `or` only, so the second
// operand reads it unassigned (IEEE 1800-2017 16.10, sequence s4)
module top;
  logic clk = 0, a, b, c, d;
  int data;
  sequence s4;
    int x;
    (a ##1 (b, x = data) ##1 c) or (d ##1 (data == x));
  endsequence
  assert property (@(posedge clk) s4);
endmodule
