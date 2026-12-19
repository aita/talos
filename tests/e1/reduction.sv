module t; logic [7:0] a=8'b1010_1010;
initial begin $display("%b%b%b%b%b%b", &a, ~&a, |a, ~|a, ^a, ~^a); $display("%b", ^8'b1000_0000); $display("%b", !a); end endmodule
