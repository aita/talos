module t; logic [3:0] hi, lo; logic c; logic [8:0] s;
initial begin {c, hi, lo} = 9'h1A5; $display("%b %h %h", c, hi, lo); {hi, lo} <= {lo, hi}; #0 $display("%h %h", hi, lo); #1 $display("%h %h", hi, lo);
 s = {1'b0, 8'hFF} + 9'd1; $display("%h", s); end endmodule
