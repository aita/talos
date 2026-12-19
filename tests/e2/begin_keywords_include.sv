// `begin_keywords in an included file, and an include inside a
// `begin_keywords region
`include "kw1995.vh"

`begin_keywords "1364-2005"
module m2005;
`include "kw_body.vh"
endmodule
`end_keywords

module t;
  m1995 a();
  m2005 b();
  logic [3:0] v;
  initial begin v = 8; #3 $display("t %0d", v); end
endmodule
