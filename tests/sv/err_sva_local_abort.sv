// rejected: an abort condition cannot reference a local variable
// (IEEE 1800-2017 16.12.14)
module top;
  logic clk = 0, a, b;
  int data;
  property p;
    int x;
    @(posedge clk) (a, x = data) |=> reject_on (x == 0) b;
  endproperty
  assert property (p);
endmodule
