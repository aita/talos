module t; logic c; logic [3:0] r;
initial begin c=1'bx; r = c ? 4'b1100 : 4'b1010; $display("%b", r); c=1'bz; r = c ? 4'd3 : 4'd3; $display("%b", r); end endmodule
