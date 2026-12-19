module t; logic [3:0] c=0;
initial begin $monitor("mon t=%0t c=%0d", $time, c); repeat (3) #10 c=c+1; c=c+1; $strobe("strobe %0d", c); #5 $finish; end
initial #10 $display("disp %0d", c); endmodule
