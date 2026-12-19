module t; logic clk=0; logic [7:0] sr=0; logic din; integer k;
always @(posedge clk) sr <= {sr[6:0], din};
initial begin for (k=0;k<10;k++) begin din = k[0] ^ k[1]; #1 clk=1; #1 clk=0; $display("%b", sr); end end endmodule
