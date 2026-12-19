module t;
initial begin fork #5 $display("A %0t", $time); #2 $display("B %0t", $time); join $display("after join %0t", $time);
 fork #3 $display("C %0t", $time); #1 $display("D %0t", $time); join_any $display("after any %0t", $time);
 fork #1 $display("E %0t", $time); join_none $display("after none %0t", $time); #10; end endmodule
