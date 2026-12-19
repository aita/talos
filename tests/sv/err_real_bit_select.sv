// rejected: a bit select of a real (IEEE 1800-2017 6.12)
module top;
  real a = 0.5;
  wire b;
  assign b = a[2];
endmodule
