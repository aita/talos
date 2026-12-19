// talos-flags: --specify
// ifnone applies per source/destination pair: an active conditional path
// from another source does not disable it
`timescale 1ns/1ns
module cell(input a, b, output y);
  assign y = a ^ b;
  specify
    if (b)  (a => y) = 3;
    if (a)  (b => y) = 5;
    ifnone  (b => y) = 7;
  endspecify
endmodule
module top;
  reg a = 0, b = 0;
  wire y;
  cell c(a, b, y);
  always @(y) $display("%0t y=%b", $time, y);
  initial begin
    #20 b = 1;   // a=0: ifnone b=>y, 7
    #20 a = 1;   // b=1: a=>y, 3
    #20 b = 0;   // a=1: b=>y, 5
    #20 $finish;
  end
endmodule
