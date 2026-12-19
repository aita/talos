module t; logic [3:0] a=4'hA; logic [7:0] b; logic [1:0] c,d;
initial begin b={a,a}; $display("%h %h %b", b, {2{a}}, {3{1'b1}}); {c,d}=4'b1101; $display("%b %b", c, d);
 $display("%h", {a[1:0], a[3:2]}); end endmodule
