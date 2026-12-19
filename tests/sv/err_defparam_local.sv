// rejected: a defparam of a local parameter (IEEE 1800-2017 23.10.1)
module m #();
  parameter P = 7;
endmodule
module top;
  m u();
  defparam u.P = 9;
endmodule
