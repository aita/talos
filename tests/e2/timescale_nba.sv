`timescale 1ns/100ps
module t;
  reg [7:0] q = 0;
  reg [7:0] d = 5;
  initial begin
    q <= #2.25 d;
    #1 d = 7;
    q <= #0.15 d;
    #0.2 $display("%t q=%0d", $realtime, q);
    #3 $display("%t q=%0d", $realtime, q);
    $display("%0t", 33.37ns);
  end
endmodule
