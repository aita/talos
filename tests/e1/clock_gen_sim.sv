module t; logic clk=0; integer n=0; always #1 clk=~clk; always @(posedge clk) n<=n+1;
initial begin #1000 $display("n=%0d t=%0t", n, $time); $finish; end endmodule
