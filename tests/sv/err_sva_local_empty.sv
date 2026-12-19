// rejected: match items on a sequence that can match empty
module top;
  logic clk = 0, a, b;
  int data;
  property p;
    int x;
    @(posedge clk) (a[*0:1], x = data) ##1 (b && x == 1);
  endproperty
  assert property (p);
endmodule
