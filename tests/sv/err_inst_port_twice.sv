// rejected: a port connected twice (IEEE 1800-2017 23.3.2.2)
module m(input a);
endmodule
module top;
  m u(.a(1'b0), .a(1'b1));
endmodule
