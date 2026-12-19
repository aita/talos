// rejected: an out-of-block body for a method declared in the class (IEEE 1800-2017 8.24)
module top;
  class C;
    function int f();
      return 1;
    endfunction
  endclass
  function int C::f();
    return 2;
  endfunction
endmodule
