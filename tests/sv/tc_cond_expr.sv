// talos-flags: --specify
// A timing check condition may be any expression (IEEE 1800-2017 31.3,
// scalar_timing_check_condition ::= expression | ...), here a comparison of
// two signals: the check is enabled only while c1 == c2. Expected output
// derived by hand: d changes 1 before each clk rise (limit 3); at 10
// c1 == c2 (violation), at 20 c1 != c2 (no check), at 30 equal again.
`timescale 1ns/1ns
module chk(input clk, input d, input c1, input c2);
  reg n;
  specify
    $setup(d, posedge clk &&& c1 == c2, 3, n);
  endspecify
endmodule
module top;
  reg clk = 0, d = 0, c1 = 0, c2 = 0;
  chk u(clk, d, c1, c2);
  initial begin
    #9 d = 1;
    #1 clk = 1;
    #5 clk = 0; c2 = 1;
    #4 d = 0;
    #1 clk = 1;
    #5 clk = 0; c1 = 1;
    #4 d = 1;
    #1 clk = 1;
    #5 $display("done n=%b", u.n);
  end
endmodule
