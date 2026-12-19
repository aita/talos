// keywords of IEEE 1800 are ordinary identifiers in source read under a
// 1364 keyword set (IEEE 1800-2017 22.14)
`begin_keywords "1364-2005"
module m1364;
  reg [7:0] chandle;
  integer logic;
  wire bit = 1'b1;
  initial begin : b
    integer int;
    chandle = 8'h5a;
    logic = 3;
    int = 4;
    #1 $display("%h %0d %0d %b", chandle, logic, int, bit);
  end
endmodule
`end_keywords
module top;
  m1364 u();
  chandle h;
  initial begin
    h = null;
    #2 $display("%0d", h == null);
  end
endmodule
