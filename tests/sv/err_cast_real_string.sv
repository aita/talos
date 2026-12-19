// rejected: a string is not an operand of a cast to real (IEEE 1800-2017 6.24.1)
module top;
  real r;
  string s;
  initial r = real'(s);
endmodule
