// rejected: `super` in a class without a base class (IEEE 1800-2017 8.15)
module top;
  class C;
    int x;
    function void f();
      super.x = 1;
    endfunction
  endclass
endmodule
