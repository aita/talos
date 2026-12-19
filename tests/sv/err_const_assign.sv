// rejected: assignment to a constant (IEEE 1800-2017 6.20.6)
module top;
  const int x = 10;
  initial x = 20;
endmodule
