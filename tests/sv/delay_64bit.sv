// Delays are 64-bit (IEEE 1800-2017 9.4.1): #4294967312 is 2^32 + 16 time units
`timescale 1ns/1ps
module t;
  reg [3:0] y; wire w; reg a; reg [63:0] big; reg [33:0] mid;
  assign #4294967312 w = a;
  initial begin
    #32 $display("early");
  end
  initial begin
    a = 1; y = 0; mid = 34'h1_0000_0010; big = 64'd10000000000;
    #4294967312 $display("%0d w=%b", $time, w);
    #(mid) $display("%0d", $time);
    y <= #mid 4'd2;
    #(mid - 1) $display("%0d y=%0d", $time, y);
    #1 $display("%0d y=%0d", $time, y);
    y = #big 4'd3;
    $display("%0d y=%0d", $time, y);
    y = #(big * 2) y + 1;
    $display("%0d y=%0d", $time, y);
    $finish;
  end
endmodule
