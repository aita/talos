module t; logic [3:0] a=4'b10xz; logic b;
initial begin $display("%b %b %b", a&4'b1111, a|4'b0000, a^4'b1111); $display("%b %b", &a, |a);
 $display("%b %b %b", a==4'b10xz, a===4'b10xz, a!==4'b10x0); b=1'bx; $display("%b %b", b&&1'b0, b||1'b1);
 $display("%b", b ? 4'b1100 : 4'b1010); end endmodule
