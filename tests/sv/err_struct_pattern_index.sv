// rejected: the keys of a structure assignment pattern are member names,
// types or default (IEEE 1800-2017 10.9.2)
module top;
  struct packed { logic [3:0] a; logic [3:0] b; } s;
  initial s = '{0: 4'h1, default: 4'h2};
endmodule
