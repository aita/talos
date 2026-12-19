// rejected: a sized enum value of another width than the base type (IEEE 1800-2017 6.19)
module top;
  enum logic [2:0] {X = 4'h2, Y = 4'h3} v;
endmodule
