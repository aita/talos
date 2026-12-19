// rejected: a bit select with a variable index as the target of a force
// (IEEE 1800-2017 10.6.2: constant bit and part selects only)
module top;
  wire [7:0] bus = 8'h00;
  integer i = 2;
  initial force bus[i] = 1'b1;
endmodule
