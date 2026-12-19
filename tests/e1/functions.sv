module t;
function integer fact(input integer n); if (n<=1) fact=1; else fact=n*fact(n-1); endfunction
function automatic logic [7:0] rev(input logic [7:0] x); for (int i=0;i<8;i++) rev[i]=x[7-i]; endfunction
function int add3(int a, int b, int c); return a+b+c; endfunction
initial begin $display("%0d %0d", fact(5), fact(10)); $display("%b", rev(8'b1100_1010)); $display("%0d", add3(1,2,3)); end endmodule
