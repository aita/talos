module t; logic [1:0] sel; logic [7:0] a=1,b=2,c=3,d=4,y;
always_comb case (sel) 2'd0: y=a; 2'd1: y=b; 2'd2: y=c; default: y=d; endcase
initial begin for (int i=0;i<4;i++) begin sel=i; #1 $display("%0d %0d", sel, y); end b=20; sel=1; #1 $display("%0d", y); end endmodule
