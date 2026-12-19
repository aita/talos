// The delayed_reference / delayed_data nets of $setuphold / $recrem are
// implicitly declared even when the module refers to them before the
// specify block (IEEE 1800-2017 §31.9); with --no-specify (timing checks
// off) they are undelayed copies of their signals.
// talos-flags: --no-specify
`timescale 1ns/1ns
module ff(input clk, input rst, input d, output reg q);
  always @(posedge dclk or posedge drst)
    if (drst) q <= 0; else q <= dd;
  specify
    $setuphold(posedge clk, d, -1, 3, , , , dclk, dd);
    $recrem(negedge rst, posedge clk, 2, -1, , , , drst);
  endspecify
endmodule
module top;
  reg clk = 0, rst = 1, d = 0;
  wire q;
  ff u(clk, rst, d, q);
  always #5 clk = ~clk;
  initial begin
    #2 rst = 0;
    #6 d = 1;
    #10 d = 0;
    #20 $finish;
  end
  initial $monitor("%0t q=%b", $time, q);
endmodule
