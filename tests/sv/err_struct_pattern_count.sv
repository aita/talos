// rejected: a positional assignment pattern with too few elements for the
// struct members (10.9.2)
module top;
  typedef struct { int a; int b; int c; } s_t;
  s_t s;
  initial s = '{1, 2};
endmodule
