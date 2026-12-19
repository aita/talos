module add(input [7:0] a, b, output [8:0] s); assign s = a + b; endmodule
module top2(input [7:0] x, output [8:0] y); wire [8:0] t; add u1(.a(x), .b(8'd1), .s(t)); assign y = t << 1; endmodule
module t; logic [7:0] x; wire [8:0] y; top2 dut(x, y);
initial begin x = 255; #1 $display("%0d", y); x = 3; #1 $display("%0d", y); end endmodule
