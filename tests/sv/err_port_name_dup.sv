// rejected: two ports of a module header with the same external name, here
// an explicit port named like an implicit one (23.2.2.1)
module m(a, .a(b));
  input a, b;
endmodule
module top;
  m u(1'b0, 1'b1);
endmodule
