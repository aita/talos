// rejected: an x value for an enum constant of a 2-state base type (6.19)
module top;
  typedef enum bit [1:0] {A = 2'b0x, B = 2'b10} e_t;
  e_t v;
  initial v = B;
endmodule
