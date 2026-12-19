module t #(parameter A=3, B=A*2, parameter [7:0] C=8'hFF); localparam D = B + 1; localparam [3:0] E = 20;
initial $display("%0d %0d %0d %0d %0d %0d", A, B, C, D, E, $bits(E)); endmodule
