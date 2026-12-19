// rejected: a member that the struct does not have (7.2)
module top;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
  s_t s;
  initial s.c = 1;
endmodule
