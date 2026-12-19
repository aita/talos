// rejected: y is assigned in one operand of `or` only, so it does not flow
// out of the `or` (IEEE 1800-2017 16.10, sequence s5)
module top;
  logic clk = 0, a, b, c, d, e;
  int data, data1, data2;
  sequence s5;
    int x, y;
    ((a ##1 (b, x = data, y = data1) ##1 c) or (d ##1 (1, x = data) ##0 (e == x))) ##1 (y == data2);
  endsequence
  assert property (@(posedge clk) s5);
endmodule
