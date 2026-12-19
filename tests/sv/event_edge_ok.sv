// valid: `edge` is posedge or negedge (IEEE 1800-2017 9.4.2)
module top;
  reg clk = 0;
  initial begin
    #5 clk = 1;
    #5 clk = 0;
    #5 clk = 1'bx;
    #5 $finish;
  end
  always @(edge clk) $display("%0t edge %b", $time, clk);
endmodule
