// A real net has no resolution function: two continuous drivers are an
// error (IEEE 1800-2017 6.7.1).
module top;
  wire real r;
  assign r = 1.5;
  assign r = 2.5;
endmodule
