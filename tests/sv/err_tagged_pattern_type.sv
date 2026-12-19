// a structure pattern does not match a value of a non-struct type
module top;
  int x;
  initial if (x matches '{.a, .b}) $display(a);
endmodule
