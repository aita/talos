// rejected: two declarations of one name in a scope (3.13)
module top;
  logic [3:0] x;
  int x;
  initial x = 1;
endmodule
