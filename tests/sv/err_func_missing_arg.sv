// rejected: an omitted argument whose formal has no default (13.5.3)
module top;
  function int f(int a, int b);
    return a + b;
  endfunction
  initial $display("%0d", f(1));
endmodule
