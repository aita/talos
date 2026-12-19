module t; logic [7:0] mem [0:15]; integer i;
initial begin for (i=0;i<16;i=i+1) mem[i]=i*3; $display("%0d %0d %0d", mem[0], mem[5], mem[15]);
 $display("%b", mem[16]); mem[2][3:0]=4'hF; $display("%h", mem[2]); end endmodule
