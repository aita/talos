// A ref static argument whose actual is forced: a run-time error
module t; int v; 
 task automatic f(ref static int r); fork #2 r=r+5; join_none endtask
 initial begin force v = 3; f(v); #1 release v; #5 $display("%0d",v); end endmodule
