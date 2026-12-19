// rejected: an output port drives its actual as an assignment does: an
// enum actual needs a value of its enum type (IEEE 1800-2017 6.19.3, 23.3.3)
typedef enum logic [2:0] {A = 3'd0, B = 3'd1} e_t;
module src(output logic [2:0] o);
  assign o = 3'd5;
endmodule
module top;
  e_t v;
  src u(.o(v));
endmodule
