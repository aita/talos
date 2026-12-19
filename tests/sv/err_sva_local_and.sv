// rejected: x is assigned in both operands of `and`, so it is blocked from
// flowing out (IEEE 1800-2017 16.10, sequence s7)
module top;
  logic clk = 0, a, b, c, d, e;
  int data, data1, data2;
  sequence s7;
    int x, y;
    ((a ##1 (b, x = data, y = data1) ##1 c) and (d ##1 (1, x = data) ##0 (e == x))) ##1 (x == data2);
  endsequence
  assert property (@(posedge clk) s7);
endmodule
