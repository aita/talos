// rejected: an override of a virtual method with another argument list (IEEE 1800-2017 8.20)
module top;
  class B;
    virtual function int f(int a);
      return a;
    endfunction
  endclass
  class D extends B;
    function int f(int a, int b);
      return a + b;
    endfunction
  endclass
endmodule
