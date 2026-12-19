// Continuous assignments are evaluated before the initial procedures start:
// an initial procedure reading nets at time 0 sees the values propagated
// from constants and initialized variables (the order is not defined by
// IEEE 1800-2017 4.7; this is the order of iverilog and other simulators)
module test;
  wire [3:0] a;
  wire [3:0] b = 4'h5;
  wire [3:0] c = 4'ha;
  wire [3:0] d;
  assign a = b;
  assign d = c;
  reg [7:0] r = 8'h3c;
  wire [3:0] hi = r[7:4];
  wire [1:0] out = r[9:8];
  wire [7:0] chain;
  assign chain[3:0] = hi;
  assign chain[7:4] = d;
  initial $display("%h %h %h %h %h %b %h", a, b, c, d, hi, out, chain);
endmodule
