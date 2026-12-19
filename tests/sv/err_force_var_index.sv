// rejected: the target of a force is a net, a variable, or a constant bit
// or part select of one, or an element named with constant indices (IEEE
// 1800-2017 10.6.2); a variable index is not allowed (iverilog agrees)
module top;
  wire w [2:1];
  integer index = 1;
  initial force w[index] = 1'b1;
endmodule
