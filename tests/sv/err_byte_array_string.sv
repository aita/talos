// rejected: a string literal assigned to an unpacked array of 4-state elements (5.9)
module top;
  logic [7:0] b [0:3] = "AB";
endmodule
