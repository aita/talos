// a real of 2**127 or more converted to an integral value: the exact
// integer value of the double, truncated to the width
module top;
  reg [15:0] q;
  reg [199:0] w;
  real r;
  initial begin
    r = 1e40;
    q = r;
    w = r;
    $display("%h %h", q, w);
    r = -3.5e38;
    w = r;
    $display("%h", w);
    q = 1.5 * 2.0 ** 140 + 0.0;
    $display("%h", q);
  end
endmodule
