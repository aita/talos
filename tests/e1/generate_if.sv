module sub #(parameter MODE=0)(input [3:0] a, output [3:0] y);
generate if (MODE==0) begin assign y = a + 1; end else if (MODE==1) begin assign y = a - 1; end else begin assign y = ~a; end endgenerate endmodule
module t; logic [3:0] a=5; wire [3:0] y0,y1,y2; sub #(0) s0(a,y0); sub #(.MODE(1)) s1(a,y1); sub #(2) s2(a,y2);
initial #1 $display("%0d %0d %0d", y0, y1, y2); endmodule
