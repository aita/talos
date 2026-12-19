// a tagged union is assigned with a tagged expression, not an assignment pattern
module top;
  typedef union tagged { int A; int B; } U;
  U u;
  initial u = '{1};
endmodule
