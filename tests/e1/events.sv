module t; logic a=0, b=0; integer n=0;
always @(a or b) n=n+1;
initial begin #1 a=1; #1 b=1; #1 a=0; b=0; #1 $display("n=%0d", n); end
initial begin @(posedge a); $display("posedge a at %0t", $time); @(negedge a); $display("negedge a at %0t", $time); end endmodule
