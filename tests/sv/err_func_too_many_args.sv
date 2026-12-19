// rejected: more arguments than the function has formals (IEEE 1800-2017 13.5)
module top;
  function int f(int a, int b);
    return a + b;
  endfunction
  initial $display("%0d", f(1, 2, 3));
endmodule
