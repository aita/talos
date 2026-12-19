module t; logic [15:0] v=16'hABCD; logic [0:7] asc=8'b1100_0101; integer i;
initial begin $display("%h %h %h", v[15:8], v[7:4], v[3:0]); for (i=0;i<4;i=i+1) $display("%h %h", v[i*4 +: 4], v[15-i*4 -: 4]);
 $display("%b %b %b", asc[0], asc[0:3], asc[4:7]); v[11:8]=4'h0; $display("%h", v); v[i]=1'b1; $display("%h %b", v, v[20]); end endmodule
