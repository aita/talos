// streaming of an unpacked struct holding a queue (its contents, 11.4.14)
// is not supported: rejected rather than streaming the handle bits
module top;
  typedef struct { int a; int q[$]; } s_t;
  s_t s;
  bit [63:0] b;
  initial b = {>>{s}};
endmodule
