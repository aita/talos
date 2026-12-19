// rejected: the local variables of a property are not visible in the
// action block of the assertion (IEEE 1800-2017 16.10)
module top;
  logic clk = 0, a, b;
  int data;
  property p;
    int x;
    @(posedge clk) (a, x = data) |=> b;
  endproperty
  assert property (p) else $display("x=%0d", x);
endmodule
