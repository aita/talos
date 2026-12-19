module t; logic [7:0] a=8'b1001_0110; logic signed [7:0] s=8'sb1001_0110;
initial begin $display("%b %b %b %b", a<<2, a>>3, s>>>2, s<<<1); $display("%b", a << 8); $display("%b", 1 << 3);
 $display("%b", a >> 4'bx); end endmodule
