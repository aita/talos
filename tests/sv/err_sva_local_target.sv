// rejected: a sequence match item can only assign a local variable
// (IEEE 1800-2017 16.10)
module top;
  logic clk = 0, a, b;
  int data, count;
  property p;
    int x;
    @(posedge clk) (a, x = data, count = x) |=> b;
  endproperty
  assert property (p);
endmodule
