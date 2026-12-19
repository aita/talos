module t; logic signed [79:0] a; logic signed [127:0] b;
initial begin a = -80'sd12345678901234567890; $display("%0d", a); $display("%d", a); b = a; $display("%h", b); b = b >>> 70; $display("%0d", b);
 $display("%0d", a / 80'sd7); $display("%0d", a % 80'sd7); $display("%b", a < 0); end endmodule
