module t; logic [3:0] a=4'hF,b=4'h1; logic [7:0] r; logic [3:0] r4;
initial begin r=a+b; r4=a+b; $display("%0d %0d %0d", r, r4, a+b);
 $display("%b", (a+b)>>1); $display("%0d", {a+b}); $display("%0d", 4'd15+4'd1 == 5'd16); end endmodule
