module t; logic [7:0] a, b, c, d;
assign b = a + 1; assign c = b * 2; always_comb d = c - a;
initial begin a=3; #1 $display("%0d %0d %0d", b, c, d); a=10; #1 $display("%0d %0d %0d", b, c, d); end endmodule
