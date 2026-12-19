// talos-flags: --specify
// Delayed signals of negative timing checks (IEEE 1800-2017 §31.9):
// - dclk, dd1 and dd2 are used before the specify block and never declared:
//   they are implicitly declared nets regardless
// - their delays are computed jointly for the checks sharing dclk, with the
//   delayed reference strictly inside each violation window:
//   check 1: window (clk+2, clk+5): dclk - dd1 in [3, 5]
//   check 2: window (clk-4, clk-1): dclk - dd2 in [-4, -2]
//   smallest solution: dclk = clk delayed by 3, dd1 = d1, dd2 = d2 delayed
//   by 5 (computed alone, check 2 would delay d2 by 2 only)
// - a vector delayed net is as wide as its signal
`timescale 1ns/1ns
module chk(input clk, input d1, input d2, input [3:0] bus);
  reg n1 = 0, n2 = 0, n3 = 0;
  reg q1, q2;
  always @(posedge dclk) begin q1 <= dd1; q2 <= dd2; end
  initial #1 $monitor("%0t dclk=%b dd1=%b dd2=%b dbus=%h q1=%b q2=%b", $time, dclk, dd1, dd2, dbus, q1, q2);
  specify
    $setuphold(posedge clk, d1, -2, 5, n1, , , dclk, dd1);
    $setuphold(posedge clk, d2, 4, -1, n2, , , dclk, dd2);
    $setuphold(posedge clk, bus, 1, 1, n3, , , , dbus);
  endspecify
endmodule
module top;
  reg clk = 0, d1 = 0, d2 = 0;
  reg [3:0] bus = 4'h3;
  chk u(clk, d1, d2, bus);
  always #10 clk = ~clk;
  // d1 changes 3 after the edge (inside its window, latched by dclk),
  // d2 changes 3 before the edge (inside its window)
  initial begin #13 d1 = 1; #20 d1 = 0; end
  initial begin #7 d2 = 1; #20 d2 = 0; end
  initial begin #15 bus = 4'ha; end
  initial #45 $finish;
endmodule
