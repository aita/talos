// specify blocks are ignored with -gno-specify (iverilog's default)
`timescale 1ns/1ps
module mux_cell(input a, input b, input s, output y, output z, output [3:0] v);
  assign y = s ? a : b;
  assign z = a ^ b;
  assign v = {a, b, a & b, a | b};
  specify
    specparam tr = 3, tf = 5;
    if (s) (a => y) = (tr, tf);
    if (!s) (b => y) = 2;
    (s => y) = 1;
    (a, b *> z) = (4, 6);
    (a *> v) = 7;
  endspecify
endmodule
module dff(input clk, input d, output reg q);
  always @(posedge clk) q <= d;
  specify
    (posedge clk => (q +: d)) = (2, 3);
  endspecify
endmodule
module top;
  reg a = 0, b = 0, s = 1, clk = 0, d = 0;
  wire y, z, q; wire [3:0] v;
  mux_cell c(a, b, s, y, z, v);
  dff f(clk, d, q);
  always #10 clk = ~clk;
  // printing starts once every output is defined (also in --two-state)
  initial #15 $monitor("%t a=%b b=%b s=%b y=%b z=%b v=%b clk=%b d=%b q=%b", $time, a, b, s, y, z, v, clk, d, q);
  initial begin
    #20 a = 1;
    #20 s = 0;
    #20 b = 1;
    #20 a = 0;
    #3 a = 1;      // shorter than the path delays: rejected
    #20 d = 1;
    #40 d = 0;
    #40 $finish;
  end
endmodule
