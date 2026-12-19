// a void member takes no value
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt v;
  initial v = tagged Invalid 0;
endmodule
