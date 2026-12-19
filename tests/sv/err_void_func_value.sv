// rejected: a void function used as a value (13.4.1)
module top;
  int r;
  function void f(int a);
    r = a;
  endfunction
  initial r = f(1) + 1;
endmodule
