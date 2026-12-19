// An ANSI output port without a data type, or with only a range or signing,
// is a net (IEEE 1800-2017 23.2.2.3): it takes several continuous drivers,
// which resolve; with a data type it is a variable.
module m(output y, output [1:0] z, output logic [1:0] v);
  assign y = 1'b1;
  assign y = 1'b0;
  assign z = 2'b01;
  assign (weak0, weak1) z = 2'b10;
  initial v = 2'b11;
endmodule
module top;
  wire y;
  wire [1:0] z, v;
  m u(y, z, v);
  initial #1 $display("%b %b %b", y, z, v);
endmodule
