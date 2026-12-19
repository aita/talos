module t; logic [3:0] q=0, d=0;
initial begin d=5; q <= #3 d; d=7; #1 $display("%0t %0d", $time, q); #3 $display("%0t %0d", $time, q); end
initial begin #2 q <= #0 4'd9; end endmodule
