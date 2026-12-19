// Package variables are static: an explicit automatic lifetime is illegal
// (IEEE 1800-2017 6.21).
package p;
  automatic int x;
endpackage
module top;
endmodule
