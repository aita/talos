// a positional structure pattern has one pattern per member
module top;
  typedef union tagged { struct { int a, b, c; } T; void N; } U;
  U u;
  initial if (u matches tagged T '{.a, .b}) $display(a);
endmodule
