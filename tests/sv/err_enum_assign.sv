// rejected: an integer assigned to an enum variable without a cast (IEEE 1800-2017 6.19.3)
module top;
  typedef enum {A, B, C} e_t;
  e_t v;
  initial v = 1;
endmodule
