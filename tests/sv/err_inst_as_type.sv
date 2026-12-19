// rejected: an instance name hides an outer type and is not a type
// (IEEE 1800-2017 3.13, 23.9)
typedef logic [7:0] i_m;
module M;
endmodule
module top;
  i_m value;
  M i_m();
endmodule
