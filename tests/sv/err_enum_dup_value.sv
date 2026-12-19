// rejected: two enum constants with the same value (6.19)
module top;
  typedef enum logic [1:0] {A = 1, B = 2, C = 1} e_t;
  e_t v;
  initial v = A;
endmodule
