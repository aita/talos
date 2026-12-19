// Explicit port expressions (IEEE 1800-2017 23.2.2.1): the external name
// differs from the internal one, and a port can be a concatenation of
// internal signals.
module m(.a(x), .b({hi, lo}), .c(y));
  input [3:0] x;
  input [1:0] hi;
  input [1:0] lo;
  output [3:0] y;
  assign y = x + {hi, lo};
endmodule
module top;
  reg [3:0] p = 4'd3, q = 4'b1001;
  wire [3:0] r, s;
  m u1(.a(p), .b(q), .c(r));
  m u2(q, p, s);
  initial #1 $display("r=%0d s=%0d hi=%b lo=%b", r, s, u1.hi, u1.lo);
endmodule
