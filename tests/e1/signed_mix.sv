module t; logic signed [3:0] s=-3; logic [3:0] u=4'd2; logic signed [7:0] r;
initial begin r=s; $display("%0d", r); r=s+u; $display("%0d", r); r=s+$signed(u); $display("%0d", r);
 $display("%0d %0d", s<u, s<$signed(u)); $display("%0d", -4'sd3 >>> 1); $display("%0d", $signed(4'b1000)); end endmodule
