// streaming a queue whose elements are structs holding queues is not
// supported: rejected rather than streaming the handle bits
module top;
  typedef struct { int a; int q[$]; } s_t;
  s_t qs[$];
  byte b[$];
  initial b = {>>{qs}};
endmodule
