// nested `begin_keywords: the innermost version is in effect
`begin_keywords "1364-2001"
module m2001;
  reg [3:0] logic, uwire;
  initial begin logic = 5; uwire = 6; #2 $display("m2001 %0d %0d", logic, uwire); end
endmodule
`begin_keywords "1800-2005"
module m1800;
  logic [3:0] x;
  integer let, global, soft;
  initial begin x = 7; let = 1; global = 2; soft = 3; #3 $display("m1800 %0d %0d %0d %0d", x, let, global, soft); end
endmodule
`end_keywords
module m2001b;
  reg [3:0] bit;
  initial begin bit = 9; #4 $display("m2001b %0d", bit); end
endmodule
`end_keywords

module t;
  m2001 a();
  m1800 b();
  m2001b c();
  int i;
  initial begin i = 42; #5 $display("t %0d", i); end
endmodule
