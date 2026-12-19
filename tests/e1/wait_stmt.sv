module t; integer c=0;
initial begin wait (c==3); $display("c reached 3 at %0t", $time); end
initial repeat (5) #2 c=c+1; endmodule
