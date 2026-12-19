// `tagged m` with m not a member of the tagged union
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt v;
  initial v = tagged Vaild 3;
endmodule
