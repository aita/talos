module t; logic [11:0] a; logic signed [7:0] s;
initial begin a='1; $display("%h", a); a='0; $display("%h", a); a='x; $display("%h", a); a='z; $display("%h", a);
 s = '1; $display("%0d", s); a = {4'h1, '1}; $display("%h", a); end endmodule
