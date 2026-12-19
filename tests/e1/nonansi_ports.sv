module m(a, b, y); input [3:0] a; input [3:0] b; output [4:0] y; reg [4:0] y;
always @(a or b) y = a + b; endmodule
module t; reg [3:0] a, b; wire [4:0] y; m u(a, b, y);
initial begin a=9; b=9; #1 $display("%0d", y); a=1; #1 $display("%0d", y); end endmodule
