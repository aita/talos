module t; logic [3:0] a=4'hF; logic [7:0] r; logic c=1;
initial begin r = c ? a + 4'h1 : 8'h0; $display("%h", r); r = (c ? a : 4'h0) + 1'b1; $display("%h", r);
 r = c ? -4'sd1 : 8'sd0; $display("%h", r); r = c ? -4'sd1 : 8'd0; $display("%h", r); end endmodule
