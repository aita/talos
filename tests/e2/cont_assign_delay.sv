`timescale 1ns/1ps
module t;
  reg a, b;
  wire #3 y = a & b;
  wire z;
  assign #(2, 4) z = a;
  wire [3:0] v;
  reg [3:0] r;
  assign #1.5 v = r;
  initial begin
    $monitor("%t a=%b b=%b y=%b z=%b v=%h", $time, a, b, y, z, v);
    a = 0; b = 1; r = 0;
    #5 a = 1;
    #1 r = 4'h3;
    #1 r = 4'h7;
    #10 a = 0;
    #1 a = 1;
    #1 a = 0;
    #10 $finish;
  end
endmodule
