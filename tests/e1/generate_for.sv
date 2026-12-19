module t; logic [7:0] a=8'b1011_0010; logic [7:0] y; genvar g;
generate for (g=0; g<8; g=g+1) begin : inv assign y[g] = ~a[g]; end endgenerate
initial #1 $display("%b", y); endmodule
