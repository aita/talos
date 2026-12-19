// rejected: a keyed assignment pattern that gives no value to member b and
// has no default (10.9.2)
module top;
  typedef struct { int a; int b; } s_t;
  s_t s;
  initial s = '{a: 1};
endmodule
