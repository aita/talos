`timescale 1ns/100ps
module t;
  reg [3:0] a, b;
  wire [3:0] y, n;
  wire s;
  and #2 ga[3:0] (y, a, b);
  not #(1.5, 0.5) gn[0:3] (n, a);
  or #1 (s, a[0], b[0]);
  wire w;
  nand #(3) gw(w, a[1], b[1]);
  initial begin
    $monitor("%t a=%b b=%b y=%b n=%b s=%b w=%b", $realtime, a, b, y, n, s, w);
    a = 4'b0000; b = 4'b1111;
    #5 a = 4'b1010;
    #5 b = 4'b0110;
    #5 a = 4'b1111;
    #0.4 a = 4'b0000;
    #5 $finish;
  end
endmodule
