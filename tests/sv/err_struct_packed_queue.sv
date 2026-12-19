// a packed struct cannot hold a queue (IEEE 1800-2017 7.2.1)
module top;
  typedef struct packed { int a; int q[$]; } p_t;
  p_t p;
endmodule
