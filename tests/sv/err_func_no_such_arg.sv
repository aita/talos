// rejected: a named argument that is not a formal of the function (13.5.4)
module top;
  function int f(int a, int b = 2);
    return a + b;
  endfunction
  initial $display("%0d", f(.a(1), .c(2)));
endmodule
