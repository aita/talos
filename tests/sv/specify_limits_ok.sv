// talos-flags: --specify
// valid counterparts of the timing-check argument rules (IEEE 1800-2017
// 31.3-31.6): limits are constant expressions (specparams included),
// $setuphold and $recrem limits may be negative, the notifier is a variable,
// $width and $period take an edge
`timescale 1ns/1ns
module ff(input clk, d, rst);
  reg n = 0;
  specify
    specparam tS = 2, tH = -1;
    $setuphold(posedge clk, d, tS, tH, n);
    $recrem(posedge rst, posedge clk, -1, 3, n);
    $width(posedge clk, tS + 1, 0, n);
    $period(negedge clk, 2 * tS, n);
  endspecify
  always @(n) $display("%0t violation", $time);
endmodule
module top;
  reg clk = 0, d = 0, rst = 0;
  ff u(clk, d, rst);
  initial begin
    #10 clk = 1;
    #10 clk = 0;
    #10 d = 1;
    #1 clk = 1;
    #20 $display("%0t done", $time);
  end
endmodule
