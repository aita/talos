module t; logic a=0; integer cnt=0;
initial begin a = 1; #0 $display("first sees cnt=%0d", cnt); end
always @(a) cnt = cnt + 1;
initial #1 $display("cnt=%0d", cnt); endmodule
