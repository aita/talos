// Hierarchical references into named procedural blocks, including a block
// nested in an unnamed one (IEEE 1800-2017 23.6, 9.3.5), and an escaped
// identifier containing a dot, which is a simple name and not a
// hierarchical one (5.6.1).
// Expected output as Verilator 5.020 (iverilog 12 binds g.f to the escaped function).
module M;
  function [7:0] f(input [7:0] value); f = value + 2; endfunction
endmodule
module top;
  M g();
  function [7:0] \g.f ;
    input [7:0] value;
    \g.f = value + 1;
  endfunction
  reg [7:0] value;
  wire [7:0] escaped = \g.f (value);
  wire [7:0] nested = g.f(value);
  initial begin : X
    reg [7:0] v;
    v = 5;
  end
  initial begin
    value = 5;
    begin : Y
      reg [7:0] w;
      w = 6;
    end
    #1 $display("%0d %0d", top.X.v, top.Y.w);
    $display("%0d %0d %0d %0d", \g.f (value), g.f(value), escaped, nested);
  end
endmodule
