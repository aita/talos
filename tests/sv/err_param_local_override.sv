// rejected: overriding a body parameter of a module with a parameter port list (IEEE 1800-2017 6.20.1)
module m #();
  parameter P = 7;
endmodule
module top;
  m #(.P(9)) u();
endmodule
