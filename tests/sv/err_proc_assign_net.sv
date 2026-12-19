// rejected: a procedural assignment to a net (IEEE 1800-2017 10.3)
module top(input a, input b);
  wire w;
  initial w = a & b;
endmodule
