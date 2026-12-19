module t; integer i=-7, j=2;
initial begin $display("%0d %0d %0d %0d", i/j, i%j, 7/-2, 7%-2); $display("%0d", 8'd7/8'd0);
 $display("%0d", 2**10); $display("%0d", (-2)**3); end endmodule
