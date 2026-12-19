// Testbench: run it with and without the SDF file (see README.md).
`timescale 1ns/1ps
module tb;
  reg clk = 0, a = 0, b = 0;
  wire q, y;
  top_gates dut(.clk(clk), .a(a), .b(b), .q(q), .y(y));
  always #5 clk = ~clk;
  initial begin
`ifdef SDF
    $sdf_annotate("examples/sdf/top_gates.sdf", dut);
`endif
    $monitor("%8.3f ns  a=%b b=%b  y=%b  q=%b", $realtime, a, b, y, q);
    #12 a = 1; b = 1;   // y falls long before the clock edge at 15
    #11 b = 0;          // 23: y reaches D 1.18 ns (SDF) before the edge at 25
    #7 $finish(0);
  end
endmodule
