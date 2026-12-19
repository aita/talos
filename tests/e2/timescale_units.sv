module a;
  timeunit 100ps;
  timeprecision 10ps;
  initial begin
    #3.33 $display("a %t %d %f", $realtime, $time, $realtime);
    $printtimescale;
  end
endmodule
`timescale 1us/1ns
module t;
  a ia();
  reg clk = 0;
  integer n = 0;
  always #0.5 clk = ~clk;
  always @(posedge clk) begin
    n = n + 1;
    $display("tick %0d at %t (%0t)", n, $time, $realtime);
    if (n == 3) $finish;
  end
  initial $monitor("mon clk=%b t=%t", clk, $realtime);
endmodule
