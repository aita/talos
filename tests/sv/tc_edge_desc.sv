// talos-flags: --specify
// Edge-control specifiers in timing checks (IEEE 1800-2017 31.5):
// $setup counts only 0->1 and x->1 clock transitions as reference events,
// $hold only 1->0 and 1->x. Expected output derived by hand (iverilog
// ignores timing checks):
//   clk: 0->1 at 10, 1->0 at 15, 0->x at 18, x->1 at 20, 1->x at 25,
//        x->0 at 28
//   d changes at 9, 13, 16, 19, 26
// - setup: references at 10 and 20, data 1 before: violations; the 1->0
//   at 15 and the 0->x at 18 are not references (data 2 before them)
// - hold: references at 15 and 25, data 1 later: violations at 16 and 26
`timescale 1ns/100ps
module chk(input clk, input d);
  specify
    $setup(d, edge [01, x1] clk, 3);
    $hold(edge [10, 1x] clk, d, 2);
  endspecify
endmodule
module top;
  reg clk = 0, d = 0;
  chk u(clk, d);
  initial begin
    #9 d = 1;
    #1 clk = 1;
    #3 d = 0;
    #2 clk = 0;
    #1 d = 1;
    #2 clk = 1'bx;
    #1 d = 0;
    #1 clk = 1;
    #5 clk = 1'bx;
    #1 d = 1;
    #2 clk = 0;
    #5 $finish;
  end
endmodule
