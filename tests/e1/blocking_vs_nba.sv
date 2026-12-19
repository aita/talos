module t; integer x;
initial begin x=0; x<=5; $display("a %0d", x); #0 $display("b %0d", x); #1 $display("c %0d", x); end endmodule
