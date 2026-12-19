// rejected: the class of an out-of-block method body must be declared (IEEE 1800-2017 8.24)
module top;
  function int Missing::f();
    return 1;
  endfunction
endmodule
