// rejected: a method of a local queue changes the queue, so it references
// it; an unassigned local variable cannot be referenced (IEEE 1800-2017
// 16.10). `int q[$] = {};` would assign it first.
module top;
  logic clk = 0, a, b;
  int data;
  property p;
    int q[$];
    @(posedge clk) (a, q.push_back(data)) |=> b;
  endproperty
  assert property (p);
endmodule
