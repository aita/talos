// rejected: a real index (IEEE 1800-2017 7.4.6)
module top;
  reg [1:0] a [1:0];
  real r;
  initial a[r] = 2'b10;
endmodule
