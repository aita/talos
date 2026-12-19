// rejected: a type name used where a value is expected
module top;
  typedef logic [3:0] nib_t;
  int x;
  initial x = nib_t + 1;
endmodule
