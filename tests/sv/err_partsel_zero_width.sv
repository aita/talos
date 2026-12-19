// rejected: an indexed part select of width 0 (IEEE 1800-2017 11.5.1)
module top;
  bit [7:0] a;
  parameter integer W = 0;
  initial a[4+:W] = a[1+:W];
endmodule
