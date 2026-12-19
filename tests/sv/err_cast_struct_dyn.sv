// a struct holding a queue is not an integral value: a size cast of it is
// an error (a bit-stream cast to an integral type is allowed)
module top;
  typedef struct { byte a; byte q[$]; } s_t;
  s_t s;
  bit [31:0] w;
  initial w = 32'(s);
endmodule
