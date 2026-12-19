module t; logic clk=0; logic [3:0] a=1,b=2;
always @(posedge clk) begin a <= b; b <= a; end
initial begin #1 clk=1; #1 $display("%0d %0d", a, b); clk=0; #1 clk=1; #1 $display("%0d %0d", a, b); end endmodule
