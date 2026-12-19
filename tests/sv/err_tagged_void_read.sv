// a void member of a tagged union has no value to read
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt v;
  int c;
  initial c = v.Invalid;
endmodule
