module t; logic [3:0][7:0] w; integer i;
initial begin w = 32'h44332211; $display("%h %h %h", w[0], w[3], w[1][3:0]); for (i=0;i<4;i++) w[i] = i*16+i; $display("%h", w);
 w[2][7:4] = 4'hF; $display("%h", w); $display("%0d", $bits(w)); end endmodule
