module t; integer r;
task automatic dbl(input integer a, output integer b); #3 b = a*2; endtask
task show(input [7:0] v); $display("show %0t %h", $time, v); endtask
initial begin dbl(21, r); $display("%0t %0d", $time, r); show(8'h5a); end endmodule
