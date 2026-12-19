// rejected: the condition of disable iff cannot reference a local variable
// (IEEE 1800-2017 16.12)
module top;
  logic clk = 0, a, b;
  int data;
  property p;
    int x;
    @(posedge clk) disable iff (x == 0) (a, x = data) |=> b;
  endproperty
  assert property (p);
endmodule
