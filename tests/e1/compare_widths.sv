module t; logic [3:0] a=4'hF; logic signed [3:0] s=-1;
initial begin $display("%b %b %b", a == 8'h0F, s == 8'hFF, s == -8'sd1); $display("%b %b", a > -1, s > -2);
 $display("%b", 4'b1010 ==? 4'b1x1x); $display("%b", 3'b101 != 3'b1x1); end endmodule
